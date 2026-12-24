import { appendPolicyFingerprint, syncChildParentTurnIndices } from "../../../payload-policy.mjs";
/**
 * @file Claude Code 宿主会话发现与读取门面（原生目录 + T3 认领屏蔽）
 */
import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { collectJsonlFiles, expandPath, isSubagentSessionPath } from "../../lib/paths.mjs";
import { fileVersionToken } from "../../lib/protocol.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { subagentExternalId } from "../../domain/subagents.mjs";
import { agentIdFromFilePath, resolveParentExternalIdForSubagent } from "../../raw/subagent-files.mjs";
import { buildParentSessionWithChildren, buildSubagentSession } from "./session-builder.mjs";

function parentNativeIdForFile(filePath) {
  return path.basename(filePath, ".jsonl") || "claude-session";
}

/** 判定某个原生文件是否被 T3 认领屏蔽集合覆盖（子代理文件按其父会话判定）。 */
export function isNativeFileClaimed(filePath, skipNativeIds) {
  if (!skipNativeIds || skipNativeIds.size === 0 || !filePath) return false;
  if (isSubagentSessionPath(filePath)) {
    return skipNativeIds.has(resolveParentExternalIdForSubagent(filePath))
      || skipNativeIds.has(parentNativeIdForFile(filePath));
  }
  return skipNativeIds.has(parentNativeIdForFile(filePath));
}

function descriptorForFile(filePath, skipNativeIds) {
  if (isNativeFileClaimed(filePath, skipNativeIds)) return null;
  const stat = statSync(filePath);
  const updatedAt = stat.mtime.toISOString();
  if (isSubagentSessionPath(filePath)) {
    const parentExternalId = resolveParentExternalIdForSubagent(filePath);
    return {
      external_id: subagentExternalId(parentExternalId, agentIdFromFilePath(filePath)),
      updated_at: updatedAt,
      source_locator: filePath,
      version_token: appendPolicyFingerprint(fileVersionToken(filePath)),
    };
  }
  return {
    external_id: parentNativeIdForFile(filePath),
    updated_at: updatedAt,
    source_locator: filePath,
    version_token: appendPolicyFingerprint(fileVersionToken(filePath)),
  };
}

/**
 * 解析任意原生会话文件：父文件产出父会话 + 子代理，子代理文件只产出自身。
 * T3 宿主复用此入口并传入外部标识/来源覆盖。
 */
export function buildSessionsFromFile(filePath, options = {}) {
  if (!filePath || !existsSync(filePath)) return [];
  if (isSubagentSessionPath(filePath)) {
    const child = buildSubagentSession(
      filePath,
      options.parentExternalId ?? resolveParentExternalIdForSubagent(filePath),
    );
    return child ? [child] : [];
  }
  return buildParentSessionWithChildren(filePath, options);
}

function collectSessions({ sourceLocation = null, sessionId = null, sourceLocator = null } = {}, options = {}) {
  const skipNativeIds = options.skipNativeIds ?? null;
  const roots = Array.isArray(options.roots) ? options.roots : [sourceLocation];
  const requestedSessionId = sessionId ?? null;
  const requestedLocator = sourceLocator ? expandPath(sourceLocator) : null;

  // 子代理文件只产出它自己那个隐藏子会话，父会话由父文件负责产出。
  if (requestedLocator && existsSync(requestedLocator)) {
    if (isNativeFileClaimed(requestedLocator, skipNativeIds)) return [];
    return buildSessionsFromFile(requestedLocator);
  }

  if (requestedSessionId) {
    if (skipNativeIds?.has(requestedSessionId)) return [];
    for (const root of roots) {
      const location = expandPath(root);
      if (!location) continue;
      for (const candidate of [
        path.join(location, `${requestedSessionId}.jsonl`),
        path.join(location, "projects", `${requestedSessionId}.jsonl`),
      ]) {
        if (existsSync(candidate)) return buildSessionsFromFile(candidate);
      }
    }
  }

  const seen = new Set();
  const sessions = [];
  for (const root of roots) {
    const location = expandPath(root);
    if (!location || !existsSync(location)) continue;
    const matchedFiles = collectJsonlFiles(location).filter((filePath) =>
      !requestedSessionId || path.basename(filePath, ".jsonl") === String(requestedSessionId),
    );
    for (const filePath of matchedFiles) {
      if (isNativeFileClaimed(filePath, skipNativeIds)) continue;
      for (const session of buildSessionsFromFile(filePath)) {
        if (seen.has(session.external_id)) continue;
        seen.add(session.external_id);
        sessions.push(session);
      }
    }
  }
  return sessions;
}

export function readSession(options = {}, hostOptions = {}) {
  return syncChildParentTurnIndices(
    collectSessions(options, hostOptions).map((session) => finalizeStructuredContentCards(session)),
  );
}

export function listSessions(sourceLocation = null, options = {}) {
  const skipNativeIds = options.skipNativeIds ?? null;
  const roots = Array.isArray(options.roots) ? options.roots : [sourceLocation];
  // 子代理文件也要出现在描述符里：增量同步靠这份集合给缺失会话打 missing 标记，
  // 漏掉它们会让隐藏子会话每轮都被误判为"源已消失"。
  const seen = new Set();
  const descriptors = [];
  for (const root of roots) {
    const location = expandPath(root);
    if (!location || !existsSync(location)) continue;
    for (const filePath of collectJsonlFiles(location)) {
      const descriptor = descriptorForFile(filePath, skipNativeIds);
      if (!descriptor || seen.has(descriptor.external_id)) continue;
      seen.add(descriptor.external_id);
      descriptors.push(descriptor);
    }
  }
  return descriptors;
}

export function createClaudeCodeHost() {
  return {
    listSessions,
    readSession,
    buildSessionsFromFile,
  };
}
