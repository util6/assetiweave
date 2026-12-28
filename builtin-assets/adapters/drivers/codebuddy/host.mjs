/**
 * @file Native CodeBuddy / WorkBuddy discovery, WorkBuddy SQLite title index,
 * canonical deduplication, and session/subagent bundle builder. Zero `node:*` imports.
 */
import { parseJsonl } from "./turns.mjs";
import {
  basenameOf,
  dirnameOf,
  extractUserContentText,
  extractUserPrompt,
  fileVersionToken,
  isInternalExecutionDirName,
  isInternalExecutionPath,
  joinPath,
  readStableJsonlLines,
  safeListDir,
  safeStat,
  sanitizeSessionShortTitle,
} from "./messages.mjs";
import {
  findSubagentsForSession,
  isSubagentSessionPath,
  linkChildrenToAnchors,
  parentExternalIdForChild,
  readInternalSessionId,
  subagentExternalId,
  subagentPurpose,
} from "./subagents.mjs";

const STANDARD_FLAVORS = [".codebuddy", ".workbuddy", ".workbuddy-ai"];
const LIST_HEAD_MAX_BYTES = 65536;

export function detectClientFlavor(filePath) {
  if (!filePath) return "codebuddy";
  return String(filePath).toLowerCase().includes("workbuddy") ? "workbuddy" : "codebuddy-cli";
}

function isDefaultEcologicalPath(host, resolved) {
  if (!resolved) return true;
  const home = host.path.normalize(host.path.expandHome("~"));
  const parent = dirnameOf(resolved);
  const base = basenameOf(resolved);
  return STANDARD_FLAVORS.includes(base) && (parent === home || dirnameOf(parent) === home);
}

export function resolveCandidateRoots(host, startLocation, sourceConfig = null) {
  const roots = new Set();
  const home = host.path.normalize(host.path.expandHome("~"));
  const config = sourceConfig && typeof sourceConfig === "object" ? sourceConfig : {};

  if (startLocation) {
    const resolved = host.path.normalize(host.path.expandHome(startLocation));
    const st = safeStat(host, resolved);
    if (st) {
      let baseDir = st.isFile ? dirnameOf(resolved) : resolved;
      if (basenameOf(baseDir) === "projects") {
        baseDir = dirnameOf(baseDir);
      }
      roots.add(baseDir);

      const parent = dirnameOf(baseDir);
      const isEcological = STANDARD_FLAVORS.includes(basenameOf(baseDir)) || parent === home;
      if (isEcological) {
        for (const flavor of STANDARD_FLAVORS) {
          const candidate = joinPath(parent, flavor);
          if (safeStat(host, candidate)?.isDir) roots.add(candidate);
        }
        const grandParent = dirnameOf(parent);
        for (const flavor of STANDARD_FLAVORS) {
          const candidate = joinPath(grandParent, flavor);
          if (safeStat(host, candidate)?.isDir) roots.add(candidate);
        }
      }
      return [...roots];
    }
  }

  for (const key of ["workbuddy_home", "codebuddy_home"]) {
    if (typeof config[key] === "string" && config[key].trim()) {
      const candidate = host.path.normalize(host.path.expandHome(config[key].trim()));
      if (safeStat(host, candidate)?.isDir) roots.add(candidate);
    }
  }

  if (roots.size === 0 || config.include_default_roots === true || (!startLocation && config.include_default_roots !== false)) {
    for (const flavor of STANDARD_FLAVORS) {
      const defaultPath = joinPath(home, flavor);
      if (safeStat(host, defaultPath)?.isDir) roots.add(defaultPath);
    }
  }
  return [...roots];
}

const _dbTitlesCache = new Map();

export function queryWorkbuddyDbTitles(host, candidateRoots = [], sourceConfig = null) {
  const dbPaths = new Set();
  for (const root of candidateRoots) {
    const candidate = joinPath(root, "workbuddy.db");
    if (safeStat(host, candidate)?.isFile) dbPaths.add(candidate);
  }
  if (candidateRoots.some((r) => isDefaultEcologicalPath(host, r)) && sourceConfig?.include_default_roots !== false) {
    const defaultDb = host.path.normalize(host.path.expandHome("~/.workbuddy/workbuddy.db"));
    if (safeStat(host, defaultDb)?.isFile) dbPaths.add(defaultDb);
  }

  const sortedPaths = [...dbPaths].sort();
  const cacheKey = sortedPaths
    .map((p) => {
      const st = safeStat(host, p);
      return `${p}\0${st?.size ?? 0}\0${st?.mtimeMs ?? 0}`;
    })
    .join("|");
  if (cacheKey && _dbTitlesCache.has(cacheKey)) {
    return _dbTitlesCache.get(cacheKey);
  }

  const map = new Map();
  for (const dbPath of sortedPaths) {
    try {
      const rows = host.sqlite.query(
        dbPath,
        "SELECT id, title, custom_title, cwd FROM sessions WHERE deleted_at IS NULL;",
        [],
      ) || [];
      for (const row of rows) {
        if (row?.id && !map.has(row.id)) {
          map.set(row.id, {
            title: row.custom_title || row.title || null,
            projectPath: row.cwd || null,
          });
        }
      }
    } catch (err) {
      const msg = String(err?.message ?? err ?? "");
      if (msg.includes("escapes allowed roots")) {
        host?.warn?.(`codebuddy sandbox denied sqlite ${dbPath}: ${msg}`);
      }
    }
  }
  if (cacheKey) _dbTitlesCache.set(cacheKey, map);
  return map;
}

function collectJsonlFiles(host, location, excludeInternalDirs = true) {
  const st = safeStat(host, location);
  if (!st) return [];
  if (st.isFile) {
    if (excludeInternalDirs && isInternalExecutionPath(host, location)) return [];
    return location.endsWith(".jsonl") && !location.endsWith(".ndjson")
      ? [{ path: location, size: st.size, mtimeMs: st.mtimeMs ?? 0 }]
      : [];
  }
  const projectsDir = basenameOf(location) === "projects"
    ? location
    : (safeStat(host, joinPath(location, "projects"))?.isDir ? joinPath(location, "projects") : location);

  const results = [];
  const walk = (dir, depth = 0) => {
    if (depth > 6) return;
    if (excludeInternalDirs && isInternalExecutionPath(host, dir)) return;
    for (const entry of safeListDir(host, dir)) {
      if (entry.isDir) {
        if (excludeInternalDirs && isInternalExecutionDirName(entry.name)) continue;
        walk(entry.path, depth + 1);
      } else if (entry.isFile && entry.name.endsWith(".jsonl") && !entry.name.endsWith(".ndjson")) {
        results.push({
          path: entry.path,
          size: typeof entry.size === "number" ? entry.size : null,
          mtimeMs: typeof entry.mtimeMs === "number" ? entry.mtimeMs : null,
        });
      }
    }
  };
  walk(projectsDir);
  return results;
}

function readSessionHeaderMeta(host, filePath, fileSize, isSubagent = false) {
  let cwd = null;
  let internalSessionId = null;
  let hasVisibleUserTurn = false;
  let parsedNonEmptyCount = 0;
  let bytesSeen = 0;
  const needUserTurn = fileSize <= LIST_HEAD_MAX_BYTES;
  const needInternalId = Boolean(isSubagent);
  try {
    host.fs.forEachJsonlLine(filePath, (raw) => {
      if (bytesSeen > LIST_HEAD_MAX_BYTES) return false;
      if (
        cwd
        && (!needInternalId || internalSessionId || parsedNonEmptyCount >= 8)
        && (!needUserTurn || hasVisibleUserTurn)
      ) {
        return false;
      }
      bytesSeen += raw.length + 1;
      if (!raw.trim()) return;
      if (!needUserTurn && raw.length > LIST_HEAD_MAX_BYTES) {
        if (!cwd) {
          const cwdMatch = raw.match(/"cwd"\s*:\s*"((?:\\.|[^"\\])*)"/);
          if (cwdMatch) {
            try {
              cwd = JSON.parse(`"${cwdMatch[1]}"`).trim() || cwd;
            } catch {}
          }
        }
        if (needInternalId && !internalSessionId && parsedNonEmptyCount < 8) {
          const sidMatch = raw.match(/"sessionId"\s*:\s*"((?:\\.|[^"\\])*)"/);
          if (sidMatch) {
            try {
              internalSessionId = JSON.parse(`"${sidMatch[1]}"`).trim() || internalSessionId;
            } catch {}
          }
        }
        parsedNonEmptyCount += 1;
        return;
      }
      let entry;
      try {
        entry = JSON.parse(raw);
      } catch {
        return;
      }
      parsedNonEmptyCount += 1;
      if (!cwd && typeof entry.cwd === "string" && entry.cwd.trim()) {
        cwd = entry.cwd.trim();
      }
      if (needInternalId && !internalSessionId && parsedNonEmptyCount <= 8 && typeof entry.sessionId === "string" && entry.sessionId.trim()) {
        internalSessionId = entry.sessionId.trim();
      }
      if (
        needUserTurn
        && !hasVisibleUserTurn
        && entry.type === "message"
        && entry.role === "user"
        && entry.providerData?.skipRun !== true
      ) {
        if (extractUserPrompt(extractUserContentText(entry))) {
          hasVisibleUserTurn = true;
        }
      }
    });
  } catch {}
  return { cwd, internalSessionId, hasVisibleUserTurn };
}

function encodeProjectDirSlug(cwd) {
  if (typeof cwd !== "string" || !cwd.trim()) return null;
  const trimmed = cwd.trim().replace(/^[/\\]+|[/\\]+$/g, "");
  if (!trimmed) return null;
  return trimmed.replace(/[/\\:]+/g, "-") || null;
}

function projectDirForSessionFile(filePath, isSubagent) {
  if (!isSubagent) return dirnameOf(filePath);
  if (basenameOf(dirnameOf(filePath)).toLowerCase() === "subagents") {
    return dirnameOf(dirnameOf(dirnameOf(filePath)));
  }
  return dirnameOf(filePath);
}

function matchesDbProjectDir(projectDirPath, dbProjectPath) {
  const slug = encodeProjectDirSlug(dbProjectPath);
  return Boolean(slug && basenameOf(projectDirPath) === slug);
}

function isBetterCandidate(candidate, existing) {
  if (candidate.matchesDbProject !== existing.matchesDbProject) return candidate.matchesDbProject;
  if (candidate.size !== existing.size) return candidate.size > existing.size;
  if (candidate.mtimeMs !== existing.mtimeMs) return candidate.mtimeMs > existing.mtimeMs;
  return candidate.filePath.localeCompare(existing.filePath) < 0;
}

function isBetterSubagentCandidate(candidate, existing) {
  if (candidate.matchesWinningParentDir !== existing.matchesWinningParentDir) {
    return candidate.matchesWinningParentDir;
  }
  return isBetterCandidate(candidate, existing);
}

export function isNativeFileClaimed(host, filePath, skipNativeIds, knownInternalId = undefined) {
  if (!skipNativeIds || skipNativeIds.size === 0 || !filePath) return false;
  const sid = basenameOf(filePath, ".jsonl");
  if (isSubagentSessionPath(filePath)) {
    const parentId = parentExternalIdForChild(host, filePath);
    const internalId = knownInternalId !== undefined
      ? knownInternalId
      : readInternalSessionId(host, filePath);
    return skipNativeIds.has(parentId) || skipNativeIds.has(sid) || (internalId ? skipNativeIds.has(internalId) : false);
  }
  return skipNativeIds.has(sid);
}

export function discoverCanonicalSessionEntries(host, sourceLocation = null, sourceConfig = null, dbTitles = null) {
  const roots = resolveCandidateRoots(host, sourceLocation, sourceConfig);
  const resolvedDbTitles = dbTitles ?? queryWorkbuddyDbTitles(host, roots, sourceConfig);
  const seenFiles = new Set();
  const allFiles = [];
  for (const r of roots) {
    for (const f of collectJsonlFiles(host, r, true)) {
      if (!seenFiles.has(f.path)) {
        seenFiles.add(f.path);
        allFiles.push(f);
      }
    }
  }

  const parentCandidates = [];
  const subagentCandidates = [];
  for (const fileInfo of allFiles) {
    const filePath = fileInfo.path;
    let size = fileInfo.size;
    let mtimeMs = fileInfo.mtimeMs;
    if (size == null || mtimeMs == null) {
      const st = safeStat(host, filePath);
      if (!st) continue;
      size = st.size;
      mtimeMs = st.mtimeMs ?? 0;
    }
    if (!size) continue;
    const isSubagent = isSubagentSessionPath(filePath);
    const head = readSessionHeaderMeta(host, filePath, size, isSubagent);
    if (isInternalExecutionPath(host, filePath) || isInternalExecutionPath(host, head.cwd)) continue;
    if (size <= LIST_HEAD_MAX_BYTES && !head.hasVisibleUserTurn) continue;

    const sid = basenameOf(filePath, ".jsonl");
    const projectDirPath = projectDirForSessionFile(filePath, isSubagent);
    if (!isSubagent) {
      const dbInfo = resolvedDbTitles.get(sid) ?? null;
      parentCandidates.push({
        externalId: sid,
        internalSessionId: head.internalSessionId ?? null,
        filePath,
        isSubagent: false,
        parentId: null,
        projectDirPath,
        matchesDbProject: matchesDbProjectDir(projectDirPath, dbInfo?.projectPath),
        size,
        mtimeMs,
        updatedAt: mtimeMs != null ? new Date(mtimeMs).toISOString() : null,
      });
    } else {
      const parentId = parentExternalIdForChild(host, filePath);
      const safeInternalId = head.internalSessionId && head.internalSessionId !== parentId ? head.internalSessionId : null;
      const externalId = safeInternalId || subagentExternalId(parentId, sid);
      const parentDbInfo = resolvedDbTitles.get(parentId) ?? null;
      subagentCandidates.push({
        externalId,
        internalSessionId: head.internalSessionId ?? null,
        filePath,
        isSubagent: true,
        parentId,
        projectDirPath,
        matchesDbProject: matchesDbProjectDir(projectDirPath, parentDbInfo?.projectPath),
        size,
        mtimeMs,
        updatedAt: mtimeMs != null ? new Date(mtimeMs).toISOString() : null,
      });
    }
  }

  const parentById = new Map();
  for (const candidate of parentCandidates) {
    const existing = parentById.get(candidate.externalId);
    if (!existing || isBetterCandidate(candidate, existing)) parentById.set(candidate.externalId, candidate);
  }
  const winningParentDir = new Map();
  for (const [parentId, winner] of parentById) winningParentDir.set(parentId, winner.projectDirPath);

  const subagentById = new Map();
  for (const candidate of subagentCandidates) {
    if (parentById.has(candidate.externalId)) continue;
    const enriched = {
      ...candidate,
      matchesWinningParentDir: Boolean(candidate.parentId && winningParentDir.get(candidate.parentId) === candidate.projectDirPath),
    };
    const existing = subagentById.get(enriched.externalId);
    if (!existing || isBetterSubagentCandidate(enriched, existing)) subagentById.set(enriched.externalId, enriched);
  }

  return [...parentById.values(), ...subagentById.values()];
}

export function buildSessionsFromFile(host, filePath, {
  parentExternalId = null,
  includeChildren = true,
  dbTitles = new Map(),
  originOverride = null,
  mainExternalId = null,
  childExternalIdForParent = null,
} = {}) {
  if (isInternalExecutionPath(host, filePath)) return [];
  if (!safeStat(host, filePath)?.isFile) return [];
  const { lines, versionToken } = readStableJsonlLines(host, filePath);
  const sid = basenameOf(filePath, ".jsonl");
  const isChild = isSubagentSessionPath(filePath);
  const initialSubagentFiles = !isChild && includeChildren
    ? findSubagentsForSession(host, filePath, sid)
    : [];
  const parsed = parseJsonl(host, lines, sid, filePath, {
    subagentFiles: !isChild && includeChildren ? initialSubagentFiles : undefined,
    externalIdForChild: childExternalIdForParent
      ? (childFile, fallbackId) => childExternalIdForParent(childFile?.sessionId || childFile?.id || fallbackId)
      : null,
  });
  if (!parsed.turns.length) return [];

  const nativeSessionId = parsed.sessionId || sid;
  const dbInfo = dbTitles.get(nativeSessionId) ?? dbTitles.get(sid);
  const resolvedProjectPath = dbInfo?.projectPath || parsed.projectPath || null;
  if (isInternalExecutionPath(host, resolvedProjectPath)) return [];

  const parentId = parentExternalId ?? parentExternalIdForChild(host, filePath);
  const rawInternalChildId = readInternalSessionId(host, filePath);
  const safeInternalChildId = rawInternalChildId && rawInternalChildId !== parentId ? rawInternalChildId : null;
  const internalChildId = safeInternalChildId || sid;
  const externalId = isChild
    ? (childExternalIdForParent
        ? childExternalIdForParent(internalChildId)
        : (safeInternalChildId || subagentExternalId(parentId, sid)))
    : (mainExternalId ?? parsed.sessionId ?? sid);
  const origin = isChild ? "subagent" : (originOverride ?? detectClientFlavor(filePath));
  const title = isChild
    ? `[子代理] ${parsed.sessionTitle || sanitizeSessionShortTitle(parsed.turns[0]?.user_text, 24) || sid}`
    : (dbInfo?.title || parsed.sessionTitle || sanitizeSessionShortTitle(parsed.turns[0]?.user_text) || "CodeBuddy 会话");

  const turns = isChild && parsed.turns.length > 0
    ? [{
      ...parsed.turns[0],
      turn_index: 0,
      parts: parsed.turns.flatMap((turn) => turn.parts ?? []),
      ended_at: parsed.turns.at(-1)?.ended_at ?? parsed.turns.at(-1)?.started_at ?? parsed.turns[0].ended_at,
      model: parsed.turns.map((turn) => turn.model).find(Boolean) ?? parsed.turns[0].model,
      turn_kind: undefined,
      agent_role: undefined,
      parent_turn_id: undefined,
      prompt_kind: undefined,
      prompt_tag: undefined,
    }]
    : parsed.turns;

  const session = {
    external_id: externalId,
    title,
    project_path: resolvedProjectPath,
    started_at: parsed.turns[0]?.started_at ?? null,
    updated_at: parsed.turns.at(-1)?.ended_at ?? parsed.turns.at(-1)?.started_at ?? null,
    source_locator: filePath,
    source_fingerprint: versionToken,
    execution_origin: origin,
    execution_purpose: isChild
      ? subagentPurpose({ parentExternalId: parentId, agentRole: null, spawnAnchor: null })
      : origin,
    user_visible: !isChild,
    turns,
  };

  const children = [];
  if (!isChild && includeChildren) {
    const subagentFiles = nativeSessionId === sid
      ? initialSubagentFiles
      : findSubagentsForSession(host, filePath, nativeSessionId);
    for (const subFile of subagentFiles) {
      for (const child of buildSessionsFromFile(host, subFile.path, {
        parentExternalId: externalId,
        includeChildren: false,
        dbTitles,
        childExternalIdForParent,
      })) {
        if (!children.some((entry) => entry.external_id === child.external_id)) children.push(child);
      }
    }
    linkChildrenToAnchors(session.turns, children);
  }
  return [session, ...children];
}

export function listNativeSessions(host, sourceLocation = null, sourceConfig = null, skipNativeIds = null) {
  const descriptors = [];
  for (const entry of discoverCanonicalSessionEntries(host, sourceLocation, sourceConfig)) {
    if (skipNativeIds?.has(entry.externalId)) continue;
    if (isNativeFileClaimed(host, entry.filePath, skipNativeIds, entry.internalSessionId)) continue;
    if (entry.isSubagent && entry.parentId && skipNativeIds?.has(entry.parentId)) continue;
    descriptors.push({
      external_id: entry.externalId,
      updated_at: entry.updatedAt,
      source_locator: entry.filePath,
      version_token: fileVersionToken(host, entry.filePath, { size: entry.size, mtimeMs: entry.mtimeMs }),
      ...(entry.isSubagent ? { is_subagent: true } : {}),
    });
  }
  return descriptors;
}

export function readNativeSessions(host, { sourceLocation = null, sourceConfig = null, sessionId = null, sourceLocator = null, skipNativeIds = null } = {}) {
  const requestedLocator = sourceLocator ? host.path.normalize(host.path.expandHome(sourceLocator)) : null;
  const resolvedSourceLocation = sourceLocation ? host.path.normalize(host.path.expandHome(sourceLocation)) : null;
  const roots = resolveCandidateRoots(host, resolvedSourceLocation, sourceConfig);
  const dbTitles = queryWorkbuddyDbTitles(host, roots, sourceConfig);

  if (requestedLocator && safeStat(host, requestedLocator)?.isFile) {
    if (isNativeFileClaimed(host, requestedLocator, skipNativeIds)) {
      return { sessions: [], skipped: [{ external_id: sessionId || basenameOf(requestedLocator, ".jsonl"), reason: "claimed_by_t3code" }] };
    }
    return { sessions: buildSessionsFromFile(host, requestedLocator, { dbTitles }), skipped: [] };
  }

  if (sessionId && skipNativeIds?.has(sessionId)) {
    return { sessions: [], skipped: [{ external_id: sessionId, reason: "claimed_by_t3code" }] };
  }

  if (resolvedSourceLocation) {
    const st = safeStat(host, resolvedSourceLocation);
    if (st?.isFile && resolvedSourceLocation.endsWith(".jsonl")) {
      if (isNativeFileClaimed(host, resolvedSourceLocation, skipNativeIds)) {
        return { sessions: [], skipped: [{ external_id: sessionId || basenameOf(resolvedSourceLocation, ".jsonl"), reason: "claimed_by_t3code" }] };
      }
      return { sessions: buildSessionsFromFile(host, resolvedSourceLocation, { dbTitles }), skipped: [] };
    }
  }

  if (sessionId) {
    for (const r of roots) {
      for (const candidate of [
        joinPath(r, `${sessionId}.jsonl`),
        joinPath(r, "projects", `${sessionId}.jsonl`),
      ]) {
        if (safeStat(host, candidate)?.isFile) {
          if (isNativeFileClaimed(host, candidate, skipNativeIds)) {
            return { sessions: [], skipped: [{ external_id: sessionId, reason: "claimed_by_t3code" }] };
          }
          return { sessions: buildSessionsFromFile(host, candidate, { dbTitles }), skipped: [] };
        }
      }
    }
  }

  const entries = discoverCanonicalSessionEntries(host, resolvedSourceLocation, sourceConfig, dbTitles);
  const sessions = [];
  const seen = new Set();
  for (const entry of entries) {
    if (skipNativeIds?.has(entry.externalId)) continue;
    if (isNativeFileClaimed(host, entry.filePath, skipNativeIds, entry.internalSessionId)) continue;
    if (entry.isSubagent && entry.parentId && skipNativeIds?.has(entry.parentId)) continue;
    if (sessionId && entry.externalId !== String(sessionId) && basenameOf(entry.filePath, ".jsonl") !== String(sessionId)) {
      continue;
    }
    for (const session of buildSessionsFromFile(host, entry.filePath, {
      dbTitles,
      includeChildren: !entry.isSubagent,
    })) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }
  return {
    sessions,
    skipped: sessions.length === 0 && sessionId ? [{ external_id: sessionId, reason: "no_turns" }] : [],
  };
}
