/**
 * @file Claude Code 宿主会话发现与读取门面
 */
import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { collectJsonlFiles, expandPath, isSubagentSessionPath } from "../../lib/paths.mjs";
import { fileVersionToken } from "../../lib/protocol.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { subagentExternalId } from "../../domain/subagents.mjs";
import { agentIdFromFilePath, resolveParentExternalIdForSubagent } from "../../raw/subagent-files.mjs";
import { buildParentSessionWithChildren, buildSubagentSession } from "./session-builder.mjs";

function collectSessions({ sourceLocation = null, sessionId = null, sourceLocator = null } = {}) {
  const location = expandPath(sourceLocation);
  if (!location || !existsSync(location)) return [];
  const requestedSessionId = sessionId ?? null;
  const requestedLocator = sourceLocator ? expandPath(sourceLocator) : null;

  // 子代理文件只产出它自己那个隐藏子会话，父会话由父文件负责产出。
  if (requestedLocator && existsSync(requestedLocator)) {
    if (isSubagentSessionPath(requestedLocator)) {
      const child = buildSubagentSession(
        requestedLocator,
        resolveParentExternalIdForSubagent(requestedLocator),
      );
      return child ? [child] : [];
    }
    return buildParentSessionWithChildren(requestedLocator);
  }

  if (requestedSessionId) {
    const directCandidate = path.join(location, `${requestedSessionId}.jsonl`);
    if (existsSync(directCandidate)) {
      return buildParentSessionWithChildren(directCandidate);
    }
  }

  const matchedFiles = collectJsonlFiles(location).filter((filePath) =>
    !requestedSessionId || path.basename(filePath, ".jsonl") === String(requestedSessionId)
  );
  const seen = new Set();
  const sessions = [];
  for (const filePath of matchedFiles) {
    const batch = isSubagentSessionPath(filePath)
      ? [buildSubagentSession(filePath, resolveParentExternalIdForSubagent(filePath))].filter(Boolean)
      : buildParentSessionWithChildren(filePath);
    for (const session of batch) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }
  return sessions;
}

export function readSession(options = {}) {
  return collectSessions(options).map((session) => finalizeStructuredContentCards(session));
}

export function listSessions(sourceLocation = null) {
  const location = expandPath(sourceLocation);
  if (!location || !existsSync(location)) return [];
  // 子代理文件也要出现在描述符里：增量同步靠这份集合给缺失会话打 missing 标记，
  // 漏掉它们会让隐藏子会话每轮都被误判为"源已消失"。
  return collectJsonlFiles(location).map((filePath) => {
    const stat = statSync(filePath);
    const externalId = isSubagentSessionPath(filePath)
      ? subagentExternalId(
        resolveParentExternalIdForSubagent(filePath),
        agentIdFromFilePath(filePath),
      )
      : path.basename(filePath, ".jsonl") || "claude-session";
    return {
      external_id: externalId,
      updated_at: stat.mtime.toISOString(),
      source_locator: filePath,
      version_token: fileVersionToken(filePath),
    };
  });
}

export function createClaudeCodeHost() {
  return {
    listSessions,
    readSession,
  };
}
