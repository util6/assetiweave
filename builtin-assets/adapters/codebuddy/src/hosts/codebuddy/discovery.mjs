import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { closeSync, existsSync, openSync, readdirSync, readSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { expandPath, isInternalExecutionDirName, isInternalExecutionPath } from "../../lib/paths.mjs";
import { fileVersionToken } from "../../lib/protocol.mjs";
import { isSubagentSessionPath, parentExternalIdForChild, subagentExternalId } from "../../domain/subagents.mjs";
import { extractUserContentText, extractUserPrompt } from "../../raw/message-extractors.mjs";
import { queryWorkbuddyDbTitles } from "./workbuddy-db.mjs";

export const LIST_HEAD_READ_BYTES = 65536;

export function detectClientFlavor(filePath) {
  if (!filePath) return "codebuddy";
  const norm = filePath.toLowerCase();
  if (norm.includes(".workbuddy") || norm.includes("workbuddy")) return "workbuddy";
  return "codebuddy-cli";
}

export function resolveCandidateRoots(startLocation) {
  const roots = new Set();
  const standardFlavors = [
    ".codebuddy",
    ".workbuddy",
    ".workbuddy-ai",
  ];

  if (startLocation) {
    const resolved = path.resolve(expandPath(startLocation));
    if (existsSync(resolved)) {
      let baseDir = resolved;
      try {
        const stat = statSync(resolved);
        if (stat.isFile()) {
          baseDir = path.dirname(resolved);
        }
      } catch {}

      if (path.basename(baseDir) === "projects") {
        baseDir = path.dirname(baseDir);
      }
      roots.add(baseDir);

      const parent = path.dirname(baseDir);
      const isEcological = standardFlavors.includes(path.basename(baseDir)) || parent === homedir();
      if (isEcological) {
        for (const flavor of standardFlavors) {
          const candidate = path.join(parent, flavor);
          if (existsSync(candidate)) roots.add(candidate);
        }
        const grandParent = path.dirname(parent);
        for (const flavor of standardFlavors) {
          const candidate = path.join(grandParent, flavor);
          if (existsSync(candidate)) roots.add(candidate);
        }
      }
      return Array.from(roots);
    }
  }

  for (const flavor of standardFlavors) {
    const defaultPath = path.join(homedir(), flavor);
    if (existsSync(defaultPath)) roots.add(defaultPath);
  }
  return Array.from(roots);
}

export function collectJsonlFiles(location, options = {}) {
  const excludeInternalDirs = options.excludeInternalDirs === true;
  const resolved = expandPath(location);
  if (!resolved || !existsSync(resolved)) return [];
  const stat = statSync(resolved);
  if (stat.isFile()) {
    if (excludeInternalDirs && isInternalExecutionPath(resolved)) return [];
    return resolved.endsWith(".jsonl") && !resolved.endsWith(".ndjson") ? [resolved] : [];
  }
  const projectsDir = path.basename(resolved) === "projects"
    ? resolved
    : existsSync(path.join(resolved, "projects"))
      ? path.join(resolved, "projects")
      : resolved;

  const results = [];
  function walk(dir, depth = 0) {
    if (depth > 6 || !existsSync(dir)) return;
    if (excludeInternalDirs && isInternalExecutionPath(dir)) return;
    try {
      const entries = readdirSync(dir, { withFileTypes: true });
      for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (excludeInternalDirs && isInternalExecutionDirName(entry.name)) {
            continue;
          }
          walk(fullPath, depth + 1);
        } else if (entry.isFile() && entry.name.endsWith(".jsonl") && !entry.name.endsWith(".ndjson")) {
          results.push(fullPath);
        }
      }
    } catch {}
  }
  walk(projectsDir);
  return results;
}

export function resolveAllJsonlFiles(sourceLocation, options = {}) {
  const roots = resolveCandidateRoots(sourceLocation);
  const seenLocators = new Set();
  const allFiles = [];
  for (const r of roots) {
    for (const f of collectJsonlFiles(r, options)) {
      if (!seenLocators.has(f)) {
        seenLocators.add(f);
        allFiles.push(f);
      }
    }
  }
  return allFiles;
}

/**
 * 轻量读取会话文件头部窗口，用于快速抽取 cwd、内部 sessionId 与小文件的轮次存在性，
 * 避免在 list_sessions 阶段对几百个历史文件全量解析。
 */
export function readSessionHeaderMeta(filePath, fileSize, maxBytes = LIST_HEAD_READ_BYTES) {
  const readSize = Math.min(fileSize, maxBytes);
  const buffer = Buffer.allocUnsafe(readSize);
  const fd = openSync(filePath, "r");
  let bytesRead = 0;
  try {
    bytesRead = readSync(fd, buffer, 0, readSize, 0);
  } finally {
    closeSync(fd);
  }
  const text = buffer.subarray(0, bytesRead).toString("utf8");
  const lines = text.split("\n");
  // 若文件超过读取窗口，最后一行可能被截断，丢弃截断尾行。
  if (fileSize > maxBytes && lines.length > 1) {
    lines.pop();
  }
  let cwd = null;
  let internalSessionId = null;
  let hasVisibleUserTurn = false;
  let parsedNonEmptyCount = 0;
  for (const raw of lines) {
    if (!raw?.trim()) continue;
    let entry;
    try {
      entry = JSON.parse(raw);
    } catch {
      continue;
    }
    parsedNonEmptyCount += 1;
    if (!cwd && typeof entry.cwd === "string" && entry.cwd.trim()) {
      cwd = entry.cwd.trim();
    }
    if (
      !internalSessionId
      && parsedNonEmptyCount <= 8
      && typeof entry.sessionId === "string"
      && entry.sessionId.trim()
    ) {
      internalSessionId = entry.sessionId.trim();
    }
    if (
      !hasVisibleUserTurn
      && entry.type === "message"
      && entry.role === "user"
      && entry.providerData?.skipRun !== true
    ) {
      const rawText = extractUserContentText(entry);
      if (extractUserPrompt(rawText)) {
        hasVisibleUserTurn = true;
      }
    }
    if (cwd && internalSessionId && hasVisibleUserTurn) break;
  }
  return { cwd, internalSessionId, hasVisibleUserTurn };
}

export function encodeProjectDirSlug(cwd) {
  if (typeof cwd !== "string" || !cwd.trim()) return null;
  const trimmed = cwd.trim().replace(/^[/\\]+|[/\\]+$/g, "");
  if (!trimmed) return null;
  return trimmed.replace(/[/\\:]+/g, "-") || null;
}

export function projectDirForSessionFile(filePath, isSubagent) {
  if (!isSubagent) return path.dirname(filePath);
  if (path.basename(path.dirname(filePath)).toLowerCase() === "subagents") {
    return path.dirname(path.dirname(path.dirname(filePath)));
  }
  return path.dirname(filePath);
}

export function matchesDbProjectDir(projectDirPath, dbProjectPath) {
  const slug = encodeProjectDirSlug(dbProjectPath);
  return Boolean(slug && path.basename(projectDirPath) === slug);
}

function isBetterCandidate(candidate, existing) {
  if (candidate.matchesDbProject !== existing.matchesDbProject) {
    return candidate.matchesDbProject;
  }
  if (candidate.size !== existing.size) {
    return candidate.size > existing.size;
  }
  if (candidate.mtimeMs !== existing.mtimeMs) {
    return candidate.mtimeMs > existing.mtimeMs;
  }
  return candidate.filePath.localeCompare(existing.filePath) < 0;
}

function isBetterSubagentCandidate(candidate, existing) {
  if (candidate.matchesWinningParentDir !== existing.matchesWinningParentDir) {
    return candidate.matchesWinningParentDir;
  }
  return isBetterCandidate(candidate, existing);
}

/**
 * 发现并按 `externalId` 收口为唯一规范文件集合，避免 WorkBuddy 会话迁移后
 * 在旧/新项目目录下残留多份副本时产出冲突的 session_descriptor。
 */
export function discoverCanonicalSessionEntries(sourceLocation = null, { dbTitles = null } = {}) {
  const roots = resolveCandidateRoots(sourceLocation);
  const resolvedDbTitles = dbTitles ?? queryWorkbuddyDbTitles(roots);
  const allFiles = resolveAllJsonlFiles(sourceLocation, { excludeInternalDirs: true });

  const parentCandidates = [];
  const subagentCandidates = [];

  for (const filePath of allFiles) {
    try {
      const stat = statSync(filePath);
      if (stat.size === 0) continue;
      const head = readSessionHeaderMeta(filePath, stat.size);
      if (isInternalExecutionPath(filePath) || isInternalExecutionPath(head.cwd)) continue;
      if (stat.size <= LIST_HEAD_READ_BYTES && !head.hasVisibleUserTurn) continue;

      const isSubagent = isSubagentSessionPath(filePath);
      const sid = path.basename(filePath, ".jsonl");
      const projectDirPath = projectDirForSessionFile(filePath, isSubagent);

      if (!isSubagent) {
        const externalId = sid;
        const dbInfo = resolvedDbTitles.get(externalId) ?? null;
        parentCandidates.push({
          externalId,
          filePath,
          isSubagent: false,
          parentId: null,
          projectDirPath,
          matchesDbProject: matchesDbProjectDir(projectDirPath, dbInfo?.projectPath),
          size: stat.size,
          mtimeMs: stat.mtimeMs,
          updatedAt: stat.mtime.toISOString(),
        });
      } else {
        const parentId = parentExternalIdForChild(filePath);
        const safeInternalId = head.internalSessionId && head.internalSessionId !== parentId
          ? head.internalSessionId
          : null;
        const externalId = safeInternalId || subagentExternalId(parentId, sid);
        const parentDbInfo = resolvedDbTitles.get(parentId) ?? null;
        subagentCandidates.push({
          externalId,
          filePath,
          isSubagent: true,
          parentId,
          projectDirPath,
          matchesDbProject: matchesDbProjectDir(projectDirPath, parentDbInfo?.projectPath),
          size: stat.size,
          mtimeMs: stat.mtimeMs,
          updatedAt: stat.mtime.toISOString(),
        });
      }
    } catch {}
  }

  const parentById = new Map();
  for (const candidate of parentCandidates) {
    const existing = parentById.get(candidate.externalId);
    if (!existing || isBetterCandidate(candidate, existing)) {
      parentById.set(candidate.externalId, candidate);
    }
  }

  const winningParentProjectDir = new Map();
  for (const [parentId, winner] of parentById) {
    winningParentProjectDir.set(parentId, winner.projectDirPath);
  }

  // 子代理描述符也必须出现：增量同步靠这份集合给缺失会话打 missing 标记，
  // 漏掉它们会让隐藏子会话每轮都被误判为源已消失。
  const subagentById = new Map();
  for (const candidate of subagentCandidates) {
    if (parentById.has(candidate.externalId)) continue;
    const enriched = {
      ...candidate,
      matchesWinningParentDir: Boolean(
        candidate.parentId && winningParentProjectDir.get(candidate.parentId) === candidate.projectDirPath,
      ),
    };
    const existing = subagentById.get(enriched.externalId);
    if (!existing || isBetterSubagentCandidate(enriched, existing)) {
      subagentById.set(enriched.externalId, enriched);
    }
  }

  return [...parentById.values(), ...subagentById.values()];
}

export function listSessions(sourceLocation = null) {
  return discoverCanonicalSessionEntries(sourceLocation).map((entry) => ({
    external_id: entry.externalId,
    updated_at: entry.updatedAt,
    source_locator: entry.filePath,
    version_token: appendPolicyFingerprint(fileVersionToken(entry.filePath)),
  }));
}
