import { appendPolicyFingerprint, syncChildParentTurnIndices } from "../../../payload-policy.mjs";
import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import { readStableJsonlFile, sanitizeSessionShortTitle } from "../../lib/protocol.mjs";
import { finalizeSessionPayload } from "../../domain/content-cards.mjs";
import {
  isSubagentSessionPath,
  linkChildrenToAnchors,
  parentExternalIdForChild,
  subagentExternalId,
  subagentPurpose,
} from "../../domain/subagents.mjs";
import { parseJsonl } from "../../raw/jsonl-parser.mjs";
import { findSubagentsForSession, readInternalSessionId } from "../../raw/subagent-files.mjs";
import {
  detectClientFlavor,
  discoverCanonicalSessionEntries,
  listSessions,
  resolveCandidateRoots,
} from "./discovery.mjs";
import { queryWorkbuddyDbTitles } from "./workbuddy-db.mjs";

/**
 * 解析一个会话文件：父会话返回 `[父会话, ...它的子代理会话]`，
 * 子代理文件只返回它自己那个隐藏子会话。
 *
 * `mainExternalId` / `childExternalIdForParent` 是 T3 Code 宿主复用本函数的钩子：
 * 允许把外部标识重写为 `t3code:<threadId>` 命名空间，其余解析、轮次用量与子代理树挂载
 * 逻辑与原生 CodeBuddy 完全一致。
 */
export function buildSessionsFromFile(filePath, {
  parentExternalId = null,
  includeChildren = true,
  dbTitles = new Map(),
  originOverride = null,
  mainExternalId = null,
  childExternalIdForParent = null,
  finalize = true,
} = {}) {
  if (isInternalExecutionPath(filePath)) return [];
  const { lines, versionToken } = readStableJsonlFile(filePath);
  const sid = path.basename(filePath, ".jsonl");
  const parsed = parseJsonl(lines, sid, filePath, {
    externalIdForChild: childExternalIdForParent
      ? (childFile, fallbackId) => childExternalIdForParent(childFile?.sessionId || childFile?.id || fallbackId)
      : null,
  });
  if (!parsed.turns.length) return [];

  const nativeSessionId = parsed.sessionId || sid;
  const dbInfo = dbTitles.get(nativeSessionId) ?? dbTitles.get(sid);
  const resolvedProjectPath = dbInfo?.projectPath || parsed.projectPath || null;
  if (isInternalExecutionPath(resolvedProjectPath)) return [];
  const isChild = isSubagentSessionPath(filePath);
  const parentId = parentExternalId ?? parentExternalIdForChild(filePath);
  const rawInternalChildId = readInternalSessionId(filePath);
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

  // 子代理会话把逐轮执行过程折进 #T1：委派 Prompt 是唯一一次真实提问，
  // 后续 "user" 行在宿主里通常是环境注入/工具回执，不应裂成额外物理轮次。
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
    project_path: dbInfo?.projectPath || parsed.projectPath || null,
    started_at: parsed.turns[0]?.started_at ?? null,
    updated_at: parsed.turns.at(-1)?.ended_at ?? parsed.turns.at(-1)?.started_at ?? null,
    source_locator: filePath,
    source_fingerprint: appendPolicyFingerprint(versionToken),
    execution_origin: origin,
    execution_purpose: isChild
      ? subagentPurpose({ parentExternalId: parentId, agentRole: null, spawnAnchor: null })
      : origin,
    user_visible: !isChild,
    turns,
  };

  const children = [];
  if (!isChild && includeChildren) {
    for (const subFile of findSubagentsForSession(filePath, nativeSessionId)) {
      for (const child of buildSessionsFromFile(subFile.path, {
        parentExternalId: externalId,
        includeChildren: false,
        dbTitles,
        childExternalIdForParent,
        finalize: false,
      })) {
        if (!children.some((entry) => entry.external_id === child.external_id)) children.push(child);
      }
    }
    linkChildrenToAnchors(session.turns, children);
  }
  const bundle = [session, ...children];
  return finalize
    ? syncChildParentTurnIndices(bundle.map((entry) => finalizeSessionPayload(entry)))
    : bundle;
}

export function readSession({ sourceLocation = null, sessionId = null, sourceLocator = null } = {}) {
  const requestedSessionId = sessionId ?? null;
  const requestedLocator = sourceLocator ? expandPath(sourceLocator) : null;
  const resolvedSourceLocation = sourceLocation ? expandPath(sourceLocation) : null;
  const roots = resolveCandidateRoots(resolvedSourceLocation);
  const dbTitles = queryWorkbuddyDbTitles(roots);

  // 1. 指定了 source_locator：直连定位解析
  if (requestedLocator && existsSync(requestedLocator)) {
    return buildSessionsFromFile(requestedLocator, { dbTitles });
  }

  // 2. sourceLocation 本身是一个已存在的 .jsonl 文件
  if (resolvedSourceLocation && existsSync(resolvedSourceLocation)) {
    try {
      const stat = statSync(resolvedSourceLocation);
      if (stat.isFile() && resolvedSourceLocation.endsWith(".jsonl")) {
        return buildSessionsFromFile(resolvedSourceLocation, { dbTitles });
      }
    } catch {}
  }

  // 3. 指定 session_id：在候选根目录下快速探测
  if (requestedSessionId) {
    for (const r of roots) {
      const directCandidates = [
        path.join(r, `${requestedSessionId}.jsonl`),
        path.join(r, "projects", `${requestedSessionId}.jsonl`),
      ];
      for (const candidate of directCandidates) {
        if (existsSync(candidate)) return buildSessionsFromFile(candidate, { dbTitles });
      }
    }
  }

  // 4. 全量扫描（或按规范去重集定位）：父子会话都产出，按 external_id 去重
  const entries = discoverCanonicalSessionEntries(resolvedSourceLocation, { dbTitles });
  const sessions = [];
  const seen = new Set();
  for (const entry of entries) {
    if (
      requestedSessionId
      && entry.externalId !== String(requestedSessionId)
      && path.basename(entry.filePath, ".jsonl") !== String(requestedSessionId)
    ) {
      continue;
    }
    for (const session of buildSessionsFromFile(entry.filePath, {
      dbTitles,
      includeChildren: !entry.isSubagent,
    })) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }
  return sessions;
}

export function createCodeBuddyHost() {
  return {
    listSessions,
    readSession,
    buildSessionsFromFile,
  };
}
