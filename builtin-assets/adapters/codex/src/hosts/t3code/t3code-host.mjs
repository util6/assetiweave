import { existsSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { CONTENT_CARD_SCHEMA_VERSION, emit, sha256 } from "../../lib/protocol.mjs";
import { sanitizeSessionShortTitle } from "../../lib/text-budget.mjs";
import { inferProjectPath } from "../../domain/project-path.mjs";
import { resolveRolloutPath, rolloutFilesForSession } from "../../raw/rollout-files.mjs";
import { buildSessionForest } from "../codex/session-forest.mjs";
import { alignCleanUserMessages, matchSegmentTurnMeta, sortProviderTurns, unwrapT3CodePromptText } from "./prompt-unwrap.mjs";
import { collectDescendantRows } from "./native-index.mjs";
import { loadCodexThreads } from "./thread-query.mjs";

const T3CODE_PREFIX = "t3code:";
const SUBAGENT_MARKER = ":subagent:";

export function makeT3CodeExternalId(threadId, subagentId = null) {
  return subagentId
    ? `${T3CODE_PREFIX}${threadId}${SUBAGENT_MARKER}${subagentId}`
    : `${T3CODE_PREFIX}${threadId}`;
}

export function parseT3CodeExternalId(externalId) {
  if (typeof externalId !== "string" || !externalId.startsWith(T3CODE_PREFIX)) return null;
  const rest = externalId.slice(T3CODE_PREFIX.length);
  const index = rest.indexOf(SUBAGENT_MARKER);
  if (index >= 0) {
    return {
      threadId: rest.slice(0, index),
      subagentId: rest.slice(index + SUBAGENT_MARKER.length) || null,
    };
  }
  return { threadId: rest, subagentId: null };
}

function toPortable(filePath) {
  if (!filePath) return filePath;
  const home = homedir();
  if (filePath === home) return "~";
  if (filePath.startsWith(`${home}${path.sep}`)) return `~/${filePath.slice(home.length + 1)}`;
  return filePath;
}

export function makeT3CodeLocator(threadId, dbPath = null, subagentId = null) {
  const sub = subagentId ? `/subagent/${encodeURIComponent(subagentId)}` : "";
  const query = dbPath ? `?db=${encodeURIComponent(toPortable(dbPath))}` : "";
  return `t3code://thread/${encodeURIComponent(threadId)}${sub}${query}`;
}

function fileToken(files) {
  if (!Array.isArray(files) || files.length === 0) return "missing";
  return files.map((filePath) => {
    try {
      const stat = statSync(filePath);
      return `${toPortable(filePath)}:${stat.size}:${stat.mtimeMs}`;
    } catch {
      return `missing:${toPortable(filePath)}`;
    }
  }).join("|");
}

function rowFiles(entry) {
  if (!entry) return [];
  const resolved = resolveRolloutPath(entry.row?.rollout_path, entry.sourceLocation);
  if (!resolved || !existsSync(resolved)) return [];
  return rolloutFilesForSession(resolved, String(entry.row.id), entry.sourceLocation);
}

function groupNativeSegments(nativeTurns) {
  const ordered = sortProviderTurns(nativeTurns);
  const segments = [];
  for (const turn of ordered) {
    const previous = segments.at(-1);
    if (previous && previous.nativeSessionId === turn.nativeSessionId) {
      previous.turnMeta.push(turn);
    } else {
      segments.push({
        nativeSessionId: turn.nativeSessionId,
        providerInstanceId: turn.providerInstanceId,
        turnMeta: [turn],
      });
    }
  }
  return segments;
}

/**
 * 外部导入线程只产出它在 T3 中新增的独立续聊段；原始导入会话仍归原生宿主所有。
 */
function selectSegments(thread) {
  const turns = thread.isImport && thread.importBase
    ? thread.nativeTurns.filter((turn) => turn.nativeSessionId !== thread.importBase)
    : thread.nativeTurns;
  return groupNativeSegments(turns);
}

function buildDelegatePurpose(thread) {
  const delegation = thread.delegation;
  if (!delegation) return null;
  const parentThreadId = delegation.parentThreadId ?? null;
  return JSON.stringify({
    kind: "delegate_task",
    parent_external_id: parentThreadId ? makeT3CodeExternalId(parentThreadId) : null,
    parent_turn_index: null,
    agent_role: null,
    spawn_anchor: null,
    delegated_from: delegation.delegatedFrom ?? null,
    parent_thread_id: parentThreadId,
    relationship_to_parent: delegation.relationshipToParent ?? null,
  });
}

function computeVersionToken(thread, segments, index) {
  const parts = [
    CONTENT_CARD_SCHEMA_VERSION,
    thread.updatedAt ?? "",
    thread.title ?? "",
    thread.archivedAt ?? "",
    thread.worktreePath ?? "",
    thread.providerInstanceId ?? "",
  ];
  const seenChildren = new Set();
  for (const segment of segments) {
    const entry = index.entries.get(segment.nativeSessionId);
    if (!entry) {
      parts.push(`unresolved:${segment.nativeSessionId}`);
      continue;
    }
    parts.push(
      segment.nativeSessionId,
      String(entry.row.updated_at ?? ""),
      fileToken(rowFiles(entry)),
    );
    for (const childRow of collectDescendantRows(String(entry.row.id), entry.hierarchy)) {
      const childId = String(childRow.id);
      if (seenChildren.has(childId)) continue;
      seenChildren.add(childId);
      parts.push(`sub:${childId}`, String(childRow.updated_at ?? ""), fileToken(rowFiles(index.entries.get(childId))));
    }
  }
  return sha256(parts.join("\0"));
}

function threadTitle(thread, turns) {
  const declared = thread.title == null ? "" : String(thread.title).trim();
  return declared || sanitizeSessionShortTitle(turns[0]?.user_text) || null;
}

function threadProject(thread, turns, inferred) {
  return thread.worktreePath
    || thread.workspaceRoot
    || inferred
    || inferProjectPath(turns)
    || null;
}

function sliceSegmentTurns(segTurns, segment, usageCount, consumedTurns) {
  if ((usageCount.get(segment.nativeSessionId) ?? 1) <= 1) return segTurns;
  const offset = consumedTurns.get(segment.nativeSessionId) ?? 0;
  const sliced = segTurns.slice(offset, offset + segment.turnMeta.length);
  consumedTurns.set(segment.nativeSessionId, offset + sliced.length);
  return sliced;
}

function remapChildren({ childEntries, rootNativeIds, mainId }) {
  const childNativeIds = new Set(childEntries.map((entry) => String(entry.session.external_id)));
  const t3ChildId = (id) => `${mainId}${SUBAGENT_MARKER}${id}`;
  const mapParent = (parentId) => {
    if (parentId == null) return null;
    const value = String(parentId);
    if (rootNativeIds.has(value)) return mainId;
    if (childNativeIds.has(value)) return t3ChildId(value);
    return mainId;
  };

  const sessions = [];
  for (const { session } of childEntries) {
    const oldId = String(session.external_id);
    session.external_id = t3ChildId(oldId);
    session.user_visible = false;
    if (typeof session.execution_purpose === "string") {
      try {
        const purpose = JSON.parse(session.execution_purpose);
        if (purpose && typeof purpose === "object" && !Array.isArray(purpose)) {
          if (Object.prototype.hasOwnProperty.call(purpose, "parent_external_id")) {
            purpose.parent_external_id = mapParent(purpose.parent_external_id);
          }
          session.execution_purpose = JSON.stringify(purpose);
        }
      } catch {}
    }
    sessions.push(session);
  }
  return { sessions, childNativeIds, t3ChildId };
}

function remapAnchorParts(sessions, childNativeIds, t3ChildId) {
  for (const session of sessions) {
    for (const turn of Array.isArray(session.turns) ? session.turns : []) {
      for (const part of Array.isArray(turn.parts) ? turn.parts : []) {
        if (part?.kind !== "subagent" || typeof part.metadata_json !== "string") continue;
        let metadata;
        try {
          metadata = JSON.parse(part.metadata_json);
        } catch {
          continue;
        }
        if (!metadata || typeof metadata !== "object") continue;
        if (metadata.child_external_id && childNativeIds.has(String(metadata.child_external_id))) {
          metadata.child_external_id = t3ChildId(String(metadata.child_external_id));
          part.metadata_json = JSON.stringify(metadata);
        }
      }
    }
  }
}

function stitchSegments(thread, index) {
  const segments = selectSegments(thread);
  const usageCount = new Map();
  for (const segment of segments) {
    usageCount.set(segment.nativeSessionId, (usageCount.get(segment.nativeSessionId) ?? 0) + 1);
  }
  const consumedTurns = new Map();
  const stitchedTurns = [];
  const turnMeta = [];
  const childEntries = [];
  const childSeen = new Set();
  const rootNativeIds = new Set();
  let inferredProject = null;
  let resolvedSegmentCount = 0;

  for (const segment of segments) {
    const entry = index.entries.get(segment.nativeSessionId);
    if (!entry) {
      emit("warning", {
        message: `T3 Code thread ${thread.threadId} missing native Codex session ${segment.nativeSessionId}`,
      });
      continue;
    }
    const forest = buildSessionForest({
      roots: [entry.row],
      hierarchy: entry.hierarchy,
      sourceLocation: entry.sourceLocation,
    });
    const rootId = String(entry.row.id);
    const rootSession = forest.get(rootId);
    if (!rootSession) {
      emit("warning", {
        message: `T3 Code thread ${thread.threadId} could not parse native Codex session ${segment.nativeSessionId}`,
      });
      continue;
    }
    resolvedSegmentCount += 1;
    rootNativeIds.add(rootId);

    const segmentTurns = sliceSegmentTurns(rootSession.turns, segment, usageCount, consumedTurns);
    const alignedMeta = matchSegmentTurnMeta(segmentTurns, segment.turnMeta);
    for (let i = 0; i < segmentTurns.length; i += 1) {
      stitchedTurns.push(segmentTurns[i]);
      turnMeta.push(alignedMeta[i]);
    }
    inferredProject ??= rootSession.project_path;

    for (const [sessionId, session] of forest) {
      if (sessionId === rootId || childSeen.has(sessionId)) continue;
      childSeen.add(sessionId);
      childEntries.push({ session });
    }
  }

  return { segments, stitchedTurns, turnMeta, childEntries, rootNativeIds, inferredProject, resolvedSegmentCount };
}

function finalizeMainSession(thread, stitched, index, source) {
  const { segments, stitchedTurns, turnMeta, childEntries, rootNativeIds, inferredProject, resolvedSegmentCount } = stitched;
  if (resolvedSegmentCount === 0 || stitchedTurns.length === 0) {
    return {
      sessions: [],
      skipReason: resolvedSegmentCount === 0 ? "missing_native_files" : "no_turns",
    };
  }

  for (const turn of stitchedTurns) {
    if (turn?.prompt_kind === "system") continue;
    const cleaned = unwrapT3CodePromptText(turn.user_text);
    if (cleaned) turn.user_text = cleaned;
  }
  alignCleanUserMessages(stitchedTurns, turnMeta, thread.userMessages ?? []);
  stitchedTurns.forEach((turn, index_) => {
    turn.turn_index = index_;
    turn.external_id = `turn-${index_}`;
  });

  const mainId = makeT3CodeExternalId(thread.threadId);
  const mainSession = {
    external_id: mainId,
    title: threadTitle(thread, stitchedTurns),
    project_path: threadProject(thread, stitchedTurns, inferredProject),
    started_at: stitchedTurns[0]?.started_at ?? thread.createdAt ?? null,
    updated_at: stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt ?? null,
    source_locator: makeT3CodeLocator(thread.threadId, source?.dbPath ?? null),
    source_fingerprint: computeVersionToken(thread, segments, index),
    user_visible: true,
    execution_origin: "codex-t3code",
    execution_purpose: buildDelegatePurpose(thread),
    turns: stitchedTurns,
  };

  const remapped = remapChildren({ childEntries, rootNativeIds, mainId });
  remapAnchorParts([mainSession, ...remapped.sessions], remapped.childNativeIds, remapped.t3ChildId);
  return { sessions: [mainSession, ...remapped.sessions], skipReason: null };
}

/** 列出 T3 Code 非删除线程及其原生子代理描述符；列表阶段零正文。 */
export function listT3CodeDescriptors(source, index) {
  const descriptors = [];
  for (const thread of loadCodexThreads(source.dbPath, { includeImport: true })) {
    const segments = selectSegments(thread);
    if (segments.length === 0) continue;
    const versionToken = computeVersionToken(thread, segments, index);
    const updatedAt = thread.updatedAt ?? thread.createdAt ?? null;
    descriptors.push({
      external_id: makeT3CodeExternalId(thread.threadId),
      title: thread.title?.trim() || undefined,
      updated_at: updatedAt == null ? new Date().toISOString() : String(updatedAt),
      source_locator: makeT3CodeLocator(thread.threadId, source.dbPath),
      version_token: versionToken,
    });

    const listedChildren = new Set();
    const mainId = makeT3CodeExternalId(thread.threadId);
    for (const segment of segments) {
      const entry = index.entries.get(segment.nativeSessionId);
      if (!entry) continue;
      for (const childRow of collectDescendantRows(String(entry.row.id), entry.hierarchy)) {
        const childId = String(childRow.id);
        if (listedChildren.has(childId)) continue;
        listedChildren.add(childId);
        const childEntry = index.entries.get(childId);
        const childUpdatedAt = childRow.updated_at ?? thread.updatedAt ?? thread.createdAt ?? null;
        descriptors.push({
          external_id: `${mainId}${SUBAGENT_MARKER}${childId}`,
          updated_at: childUpdatedAt == null ? new Date().toISOString() : String(childUpdatedAt),
          source_locator: makeT3CodeLocator(thread.threadId, source.dbPath, childId),
          version_token: fileToken(rowFiles(childEntry)),
        });
      }
    }
  }
  return descriptors;
}

function readMainThread(thread, index, source) {
  const stitched = stitchSegments(thread, index);
  return finalizeMainSession(thread, stitched, index, source);
}

function readChildThread(thread, subagentId, index, source) {
  const segments = selectSegments(thread);
  const mainId = makeT3CodeExternalId(thread.threadId);
  const t3ChildId = (id) => `${mainId}${SUBAGENT_MARKER}${id}`;
  for (const segment of segments) {
    const entry = index.entries.get(segment.nativeSessionId);
    if (!entry) continue;
    const forest = buildSessionForest({
      roots: [entry.row],
      hierarchy: entry.hierarchy,
      sourceLocation: entry.sourceLocation,
    });
    const target = forest.get(String(subagentId));
    if (!target) continue;
    const rootId = String(entry.row.id);
    const mapParent = (parentId) => {
      if (parentId == null) return null;
      const value = String(parentId);
      return value === rootId ? mainId : t3ChildId(value);
    };
    target.external_id = t3ChildId(String(subagentId));
    target.user_visible = false;
    target.source_locator = makeT3CodeLocator(thread.threadId, source?.dbPath ?? null, subagentId);
    if (typeof target.execution_purpose === "string") {
      try {
        const purpose = JSON.parse(target.execution_purpose);
        if (purpose && typeof purpose === "object" && !Array.isArray(purpose)) {
          if (Object.prototype.hasOwnProperty.call(purpose, "parent_external_id")) {
            purpose.parent_external_id = mapParent(purpose.parent_external_id);
          }
          target.execution_purpose = JSON.stringify(purpose);
        }
      } catch {}
    }
    const descendantIds = new Set(collectDescendantRows(String(subagentId), entry.hierarchy).map((row) => String(row.id)));
    remapAnchorParts([target], descendantIds, t3ChildId);
    return { sessions: [target], skipReason: null };
  }
  return { sessions: [], skipReason: "missing_native_files" };
}

export function readT3CodeThread(source, { threadId, subagentId = null, userMessages = [] }, index) {
  const thread = loadCodexThreads(source.dbPath, {
    threadId,
    includeDeleted: false,
    includeImport: true,
  }).find((candidate) => candidate.threadId === threadId) ?? null;
  if (!thread) return { sessions: [], skipReason: "not_found" };
  const withMessages = { ...thread, userMessages };
  return subagentId
    ? readChildThread(withMessages, subagentId, index, source)
    : readMainThread(withMessages, index, source);
}

/** 全量读取（无指定 session_id）时按线程顺序产出。 */
export function readAllT3CodeThreads(source, index) {
  const sessions = [];
  const seen = new Set();
  for (const thread of loadCodexThreads(source.dbPath, { includeImport: true })) {
    const result = readT3CodeThread(source, { threadId: thread.threadId }, index);
    for (const session of result.sessions) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }
  return sessions;
}
