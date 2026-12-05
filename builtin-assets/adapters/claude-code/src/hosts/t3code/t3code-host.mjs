/**
 * @file T3 Code 独立源宿主：认领屏蔽、多账号目录聚合与多段原生会话缝合。
 */
import path from "node:path";
import { CONTENT_CARD_SCHEMA_VERSION, sha256 } from "../../lib/protocol.mjs";
import { sanitizeSessionShortTitle } from "../../lib/text.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { buildSessionsFromFile } from "../claude-code/claude-code-host.mjs";
import { linkChildrenToAnchors } from "../claude-code/session-builder.mjs";
import { aggregateNativeRoots, discoverClaudeInstances } from "./instances.mjs";
import { normalizeNativeSessionId } from "./ids.mjs";
import { collectSubagentFiles, createNativeLocator, statOrNull } from "./native-locator.mjs";
import { alignCleanUserMessages, matchSegmentTurnMeta, sortProviderTurns, unwrapT3CodePromptText } from "./prompt-unwrap.mjs";
import { resolveDefaultT3CodeSource, resolveT3CodeSourceFromLocation } from "./source-resolve.mjs";
import { readClaudeThreads, readClaudeUserMessages } from "./thread-query.mjs";

const T3CODE_PREFIX = "t3code:";
const T3CODE_LOCATOR_PROTOCOL = "t3code:";
const T3CODE_ORIGIN = "claude-code-t3code";

export function makeT3CodeExternalId(threadId, subagentId = null) {
  return subagentId ? `${T3CODE_PREFIX}${threadId}:subagent:${subagentId}` : `${T3CODE_PREFIX}${threadId}`;
}

export function makeT3CodeLocator(threadId, dbPath, subagentId = null) {
  const sub = subagentId ? `/subagent/${encodeURIComponent(subagentId)}` : "";
  return `t3code://thread/${encodeURIComponent(threadId)}${sub}?db=${encodeURIComponent(dbPath)}`;
}

export function parseT3CodeExternalId(externalId) {
  if (typeof externalId !== "string" || !externalId.startsWith(T3CODE_PREFIX)) return null;
  const rest = externalId.slice(T3CODE_PREFIX.length);
  const subIndex = rest.indexOf(":subagent:");
  if (subIndex >= 0) {
    return {
      threadId: rest.slice(0, subIndex),
      subagentId: rest.slice(subIndex + ":subagent:".length) || null,
    };
  }
  return { threadId: rest, subagentId: null };
}

export function parseT3CodeLocator(locator) {
  if (typeof locator !== "string" || !locator.startsWith("t3code://")) return null;
  try {
    const url = new URL(locator);
    if (url.protocol !== T3CODE_LOCATOR_PROTOCOL) return null;
    const parts = url.pathname.split("/").filter(Boolean).map((part) => decodeURIComponent(part));
    let threadId = null;
    let subagentId = null;
    if (url.hostname === "thread" && parts.length >= 1) {
      threadId = parts[0];
      if (parts[1] === "subagent" && parts[2]) subagentId = parts[2];
    } else if (parts[0] === "thread" && parts[1]) {
      threadId = parts[1];
      if (parts[2] === "subagent" && parts[3]) subagentId = parts[3];
    }
    if (!threadId) return null;
    const dbParam = url.searchParams.get("db");
    return { threadId, subagentId, dbPath: dbParam ? path.resolve(dbParam) : null };
  } catch {
    return null;
  }
}

function importBaseNativeId(thread) {
  if (!thread?.isImport) return null;
  const match = String(thread.threadId ?? "").match(/^import:[^:]+:(.+)$/);
  return match ? normalizeNativeSessionId(match[1]) : null;
}

/**
 * 导入线程的续聊段：只有导入基线段仍在该线程绑定中时，才判定其余原生段是 T3 新增的续聊段；
 * 基线段始终归原生宿主所有，绝不纳入认领或缝合。
 * 已删除的导入线程不会产出任何 T3 会话，其续聊段仍会被屏蔽，因此不会复活。
 */
function selectThreadTurns(thread) {
  if (!thread?.isImport) return thread?.claudeTurns ?? [];
  const base = importBaseNativeId(thread);
  if (!base) return [];
  const allNative = [
    ...(thread.nativeIds ?? []),
    ...(thread.claudeTurns ?? []).map((turn) => turn.nativeSessionId),
  ];
  const basePresent = allNative.some((nativeId) => normalizeNativeSessionId(nativeId) === base);
  if (!basePresent) return [];
  return (thread.claudeTurns ?? []).filter(
    (turn) => normalizeNativeSessionId(turn.nativeSessionId) !== base,
  );
}

function buildSegments(turns) {
  const ordered = sortProviderTurns(turns);
  const segments = [];
  for (const turn of ordered) {
    const prev = segments.at(-1);
    if (prev
      && prev.nativeSessionId === turn.nativeSessionId
      && (prev.providerInstanceId ?? null) === (turn.providerInstanceId ?? null)) {
      prev.turnMeta.push(turn);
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

function segmentKey(segment) {
  return `${segment.providerInstanceId ?? ""}::${segment.nativeSessionId}`;
}

function sliceSegmentTurns(segmentTurns, segment, usageCount, consumed) {
  if ((usageCount.get(segmentKey(segment)) ?? 1) <= 1) return segmentTurns;
  const offset = consumed.get(segmentKey(segment)) ?? 0;
  const sliced = segmentTurns.slice(offset, offset + segment.turnMeta.length);
  consumed.set(segmentKey(segment), offset + sliced.length);
  return sliced;
}

function computeVersionToken(thread, resolvedSegments, subagents, projectPath) {
  const fileParts = resolvedSegments.map((segment) => {
    if (!segment.located?.filePath) return `missing:${segment.nativeSessionId}`;
    const stat = statOrNull(segment.located.filePath);
    return stat ? `${segment.located.filePath}:${stat.size}:${stat.mtimeMs}` : `missing:${segment.nativeSessionId}`;
  });
  const subParts = subagents.map((sub) => `${sub.childId}:${sub.size}:${sub.mtimeMs}`);
  return sha256([
    CONTENT_CARD_SCHEMA_VERSION,
    thread.updatedAt ?? "",
    thread.title ?? "",
    thread.archivedAt ?? "",
    projectPath ?? "",
    String(subagents.length),
    ...fileParts,
    ...subParts,
  ].join("\0"));
}

function buildDelegatePurpose(thread) {
  const parentThreadId = thread.parentThreadId ?? null;
  const relationship = thread.relationshipToParent ?? null;
  const delegatedFrom = thread.delegatedFrom ?? null;
  const isDelegated = Boolean(parentThreadId || delegatedFrom)
    || (relationship === "subagent" && thread.creationSource !== "provider");
  if (!isDelegated) return null;
  return JSON.stringify({
    kind: "delegate_task",
    parent_external_id: parentThreadId ? makeT3CodeExternalId(parentThreadId) : null,
    parent_turn_index: null,
    agent_role: null,
    spawn_anchor: null,
    delegated_from: delegatedFrom,
    parent_thread_id: parentThreadId,
    relationship_to_parent: relationship,
  });
}

export function createT3CodeHost() {
  function resolveActiveSource(sourceLocation, locatorDbPath = null) {
    if (locatorDbPath) {
      const byLocator = resolveT3CodeSourceFromLocation(locatorDbPath);
      if (byLocator) return byLocator;
    }
    const location = typeof sourceLocation === "string" && sourceLocation.trim() ? sourceLocation : null;
    if (location) {
      // 显式 location 但并非 T3 源时，严格不越界回落到宿主机默认 T3 目录。
      return resolveT3CodeSourceFromLocation(location);
    }
    return resolveDefaultT3CodeSource();
  }

  function loadState(source) {
    if (!source) return null;
    const { threads } = readClaudeThreads(source.dbPath);
    const instances = discoverClaudeInstances(source.stateRoot);
    const roots = aggregateNativeRoots(source.stateRoot, instances);
    return {
      source,
      threads,
      threadMap: new Map(threads.map((thread) => [thread.threadId, thread])),
      locator: createNativeLocator(roots, instances),
    };
  }

  function locateThread(thread, state) {
    const segments = buildSegments(selectThreadTurns(thread));
    const resolvedSegments = segments.map((segment) => ({
      ...segment,
      located: state.locator.locate(segment.nativeSessionId, segment.providerInstanceId),
    }));
    return { resolvedSegments, subagents: collectSubagentFiles(resolvedSegments) };
  }

  function readThread(thread, state) {
    const { resolvedSegments, subagents } = locateThread(thread, state);
    const threadExternalId = makeT3CodeExternalId(thread.threadId);

    const usageCount = new Map();
    for (const segment of resolvedSegments) {
      const key = segmentKey(segment);
      usageCount.set(key, (usageCount.get(key) ?? 0) + 1);
    }
    const consumed = new Map();

    const stitchedTurns = [];
    const stitchedMeta = [];
    const childrenByExternalId = new Map();
    let inferredProjectPath = null;
    let resolvedCount = 0;

    for (const segment of resolvedSegments) {
      if (!segment.located) continue;
      let built;
      try {
        built = buildSessionsFromFile(segment.located.filePath, {
          parentExternalId: threadExternalId,
          mainExternalId: threadExternalId,
          originOverride: T3CODE_ORIGIN,
        });
      } catch {
        // 单个原生文件瞬时不可读时降级跳过该段，不阻断整条线程解析。
        continue;
      }
      if (!built.length) continue;
      resolvedCount += 1;
      const segmentTurns = sliceSegmentTurns(built[0].turns, segment, usageCount, consumed);
      const alignedMeta = matchSegmentTurnMeta(segmentTurns, segment.turnMeta);
      for (let index = 0; index < segmentTurns.length; index += 1) {
        stitchedTurns.push(segmentTurns[index]);
        stitchedMeta.push(alignedMeta[index]);
      }
      inferredProjectPath ??= built[0].project_path ?? null;
      for (const child of built.slice(1)) {
        if (!childrenByExternalId.has(child.external_id)) childrenByExternalId.set(child.external_id, child);
      }
    }

    if (resolvedCount === 0 || stitchedTurns.length === 0) {
      return {
        sessions: [],
        skipReason: resolvedCount === 0 ? "missing_native_files" : "no_turns",
      };
    }

    const messages = readClaudeUserMessages(state.source.dbPath, thread.threadId);
    const matched = alignCleanUserMessages(stitchedTurns, stitchedMeta, messages);
    stitchedTurns.forEach((turn, index) => {
      if (!matched.has(index) && turn?.prompt_kind !== "system") {
        const unwrapped = unwrapT3CodePromptText(turn.user_text);
        if (unwrapped) turn.user_text = unwrapped;
      }
      turn.turn_index = index;
      turn.external_id = `turn-${index}`;
    });

    const children = [...childrenByExternalId.values()];
    linkChildrenToAnchors(stitchedTurns, children);

    const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
    const projectPath = dbProjectPath || inferredProjectPath || null;
    const title = thread.title?.trim()
      || sanitizeSessionShortTitle(stitchedTurns[0]?.user_text)
      || "Claude Code 会话";
    const mainSession = {
      external_id: threadExternalId,
      title,
      project_path: projectPath,
      started_at: stitchedTurns[0]?.started_at ?? thread.createdAt ?? null,
      updated_at: stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt ?? null,
      source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
      source_fingerprint: computeVersionToken(thread, resolvedSegments, subagents, dbProjectPath),
      user_visible: true,
      execution_origin: T3CODE_ORIGIN,
      execution_purpose: buildDelegatePurpose(thread),
      turns: stitchedTurns,
    };

    return {
      sessions: [mainSession, ...children].map((session) => finalizeStructuredContentCards(session)),
      skipReason: null,
    };
  }

  function listSessions({ sourceLocation = null } = {}) {
    const state = loadState(resolveActiveSource(sourceLocation));
    if (!state) return [];
    const descriptors = [];
    for (const thread of state.threads) {
      if (thread.isMirror || thread.deleted || selectThreadTurns(thread).length === 0) continue;
      const { resolvedSegments, subagents } = locateThread(thread, state);
      const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
      descriptors.push({
        external_id: makeT3CodeExternalId(thread.threadId),
        title: thread.title?.trim() || undefined,
        updated_at: thread.updatedAt ?? thread.createdAt ?? new Date().toISOString(),
        source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
        version_token: computeVersionToken(thread, resolvedSegments, subagents, dbProjectPath),
      });
      for (const sub of subagents) {
        descriptors.push({
          external_id: makeT3CodeExternalId(thread.threadId, sub.childId),
          updated_at: new Date(sub.mtimeMs || Date.now()).toISOString(),
          source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath, sub.childId),
          version_token: `${sub.size}:${sub.mtimeMs}`,
        });
      }
    }
    return descriptors;
  }

  function readSession({ sourceLocation = null, sessionId = null, sourceLocator = null } = {}) {
    const parsedLocator = parseT3CodeLocator(sourceLocator);
    const parsedId = parseT3CodeExternalId(sessionId);
    const threadId = parsedLocator?.threadId ?? parsedId?.threadId ?? null;
    const subagentId = parsedLocator?.subagentId ?? parsedId?.subagentId ?? null;
    if (!threadId) return { sessions: [], skipReason: "not_found" };

    const state = loadState(resolveActiveSource(sourceLocation, parsedLocator?.dbPath));
    if (!state) return { sessions: [], skipReason: "missing_source" };
    const thread = state.threadMap.get(threadId);
    if (!thread) return { sessions: [], skipReason: "not_found" };
    if (thread.isMirror) return { sessions: [], skipReason: "mirror_subagent_row" };
    if (selectThreadTurns(thread).length === 0) {
      return { sessions: [], skipReason: thread.isImport ? "external_import" : "no_turns" };
    }
    if (thread.deleted) return { sessions: [], skipReason: "deleted_thread" };

    const result = readThread(thread, state);
    if (!subagentId) return result;
    const targetId = makeT3CodeExternalId(threadId, subagentId);
    const target = result.sessions.find((session) => session.external_id === targetId);
    return target ? { sessions: [target], skipReason: null } : { sessions: [], skipReason: "missing_native_files" };
  }

  function claimedNativeIds() {
    const source = resolveDefaultT3CodeSource();
    if (!source) return new Set();
    const { threads } = readClaudeThreads(source.dbPath);
    const claimed = new Set();
    for (const thread of threads) {
      // 非命名空间形态的镜像投影行（双 JSON 字段命中）不是独立会话，绝不进入屏蔽集合，
      // 避免把原生子代理会话误当成顶层会话屏蔽掉。命名空间形态维持既有屏蔽语义。
      const isNamespaceMirror = String(thread.threadId ?? "").startsWith("thread:subagent:");
      const isFieldMirror = thread.creationSource === "provider" && thread.relationshipToParent === "subagent";
      if (isFieldMirror && !isNamespaceMirror) continue;
      const base = importBaseNativeId(thread);
      // 纯导入线程的基座段保持原生归属；只有真正新增的续聊段才纳入认领。
      if (thread.isImport && selectThreadTurns(thread).length === 0) continue;
      for (const nativeId of thread.nativeIds) {
        if (base && normalizeNativeSessionId(nativeId) === base) continue;
        claimed.add(nativeId);
      }
    }
    return claimed;
  }

  return {
    id: "t3code",
    listSessions,
    readSession,
    claimedNativeIds,
  };
}
