import { appendPolicyFingerprint, syncChildParentTurnIndices } from "../../../payload-policy.mjs";
import path from "node:path";
import { CONTENT_CARD_SCHEMA_VERSION, sha256, sanitizeSessionShortTitle } from "../../lib/protocol.mjs";
import { expandPath } from "../../lib/paths.mjs";
import { finalizeSessionPayload } from "../../domain/content-cards.mjs";
import { linkChildrenToAnchors } from "../../domain/subagents.mjs";
import { findSubagentsForSession } from "../../raw/subagent-files.mjs";
import { buildSessionsFromFile } from "../codebuddy/codebuddy-host.mjs";
import { createNativeSessionLocator, discoverInstances, statOrNull } from "./instances.mjs";
import { alignCleanUserMessages, matchSegmentTurnMeta, sortProviderTurns, unwrapT3CodePromptText } from "./prompt-unwrap.mjs";
import { readThreadMessages, readThreadSummaries } from "./schema-db.mjs";
import { resolveDefaultT3CodeSource, resolveT3CodeSourceFromLocation } from "./source-resolve.mjs";

const T3CODE_PREFIX = "t3code:";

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
  const subIdx = rest.indexOf(":subagent:");
  if (subIdx >= 0) {
    return {
      threadId: rest.slice(0, subIdx),
      subagentId: rest.slice(subIdx + ":subagent:".length) || null,
    };
  }
  return { threadId: rest, subagentId: null };
}

export function parseT3CodeLocator(locator) {
  if (typeof locator !== "string" || !locator.startsWith("t3code://")) return null;
  try {
    const url = new URL(locator);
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
    return { threadId, subagentId, dbPath: dbParam ? path.resolve(expandPath(dbParam)) : null };
  } catch {
    return null;
  }
}

function isExcludedThread(thread) {
  if (!thread?.threadId) return true;
  if (thread.threadId.startsWith("thread:subagent:")) return true;
  if (thread.creationSource === "provider" && thread.relationshipToParent === "subagent") return true;
  if (thread.threadId.startsWith("import:") || thread.historyOrigin === "v1_import") return true;
  return false;
}

function isDelegatedThread(thread) {
  return thread.relationshipToParent === "subagent" && thread.creationSource !== "provider";
}

function buildSegments(turns) {
  const ordered = sortProviderTurns(turns);
  const segments = [];
  for (const turn of ordered) {
    const prev = segments.at(-1);
    if (prev && prev.nativeSessionId === turn.nativeSessionId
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

function sliceSegmentTurns(segTurns, segment, usageCount, consumed) {
  if ((usageCount.get(segmentKey(segment)) ?? 1) <= 1) return segTurns;
  const offset = consumed.get(segmentKey(segment)) ?? 0;
  const sliced = segTurns.slice(offset, offset + segment.turnMeta.length);
  consumed.set(segmentKey(segment), offset + sliced.length);
  return sliced;
}

function collectSubagentFiles(resolvedSegments, threadId) {
  const byExternalId = new Map();
  const visited = new Set();
  const walk = (filePath, nativeId) => {
    for (const entry of findSubagentsForSession(filePath, nativeId)) {
      const childId = entry.sessionId || entry.id;
      const externalId = makeT3CodeExternalId(threadId, childId);
      if (visited.has(externalId)) continue;
      visited.add(externalId);
      const stat = statOrNull(entry.path);
      byExternalId.set(externalId, {
        childId,
        filePath: entry.path,
        size: stat?.size ?? 0,
        mtimeMs: stat?.mtimeMs ?? 0,
      });
      walk(entry.path, childId);
    }
  };
  for (const segment of resolvedSegments) {
    if (segment.located?.filePath) walk(segment.located.filePath, segment.nativeSessionId);
  }
  return Array.from(byExternalId.values());
}

function computeVersionToken(thread, resolvedSegments, subagents, dbProjectPath) {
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
    dbProjectPath ?? "",
    String(subagents.length),
    ...fileParts,
    ...subParts,
  ].join("\0"));
}

function originFor(resolvedSegments, locator) {
  for (const segment of resolvedSegments) {
    if (!segment.located) continue;
    const flavor = locator.flavorOf(segment.located);
    return flavor === "workbuddy" ? "workbuddy-t3code" : "codebuddy-t3code";
  }
  return "codebuddy-t3code";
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
    const instances = discoverInstances(source.stateRoot);
    const allowedInstanceIds = new Set(instances.map((instance) => instance.instanceId));
    const { threads } = readThreadSummaries(source.dbPath, { instanceIds: allowedInstanceIds });
    const locator = createNativeSessionLocator(instances);
    return {
      source,
      threads,
      locator,
      threadMap: new Map(threads.map((thread) => [thread.threadId, thread])),
    };
  }

  function locateThread(thread, state) {
    const segments = buildSegments(thread.acpTurns);
    const resolvedSegments = segments.map((segment) => ({
      ...segment,
      located: state.locator.locate(segment.nativeSessionId, segment.providerInstanceId),
    }));
    return { resolvedSegments, subagents: collectSubagentFiles(resolvedSegments, thread.threadId) };
  }

  function readThread(thread, state) {
    const { resolvedSegments, subagents } = locateThread(thread, state);
    const threadExternalId = makeT3CodeExternalId(thread.threadId);
    const childExternalIdForParent = (childId) => makeT3CodeExternalId(thread.threadId, childId);
    const origin = originFor(resolvedSegments, state.locator);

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
          includeChildren: true,
          originOverride: origin,
          childExternalIdForParent,
          finalize: false,
        });
      } catch {
        // 单个原生文件瞬时不可读时降级跳过该段，不阻断整条线程解析。
        continue;
      }
      if (!built.length) continue;
      resolvedCount += 1;
      const segTurns = sliceSegmentTurns(built[0].turns, segment, usageCount, consumed);
      const alignedMeta = matchSegmentTurnMeta(segTurns, segment.turnMeta);
      for (let idx = 0; idx < segTurns.length; idx += 1) {
        stitchedTurns.push(segTurns[idx]);
        stitchedMeta.push(alignedMeta[idx]);
      }
      inferredProjectPath ??= built[0].project_path ?? null;
      for (const child of built.slice(1)) {
        if (!childrenByExternalId.has(child.external_id)) childrenByExternalId.set(child.external_id, child);
      }
    }

    if (resolvedCount === 0 || stitchedTurns.length === 0) return [];

    let dbMessages = [];
    try {
      dbMessages = readThreadMessages(state.source.dbPath, thread.threadId);
    } catch {
      dbMessages = [];
    }
    const matched = alignCleanUserMessages(stitchedTurns, stitchedMeta, dbMessages);
    stitchedTurns.forEach((turn, idx) => {
      if (!matched.has(idx) && turn?.prompt_kind !== "system") {
        const unwrapped = unwrapT3CodePromptText(turn.user_text);
        if (unwrapped) turn.user_text = unwrapped;
      }
      turn.turn_index = idx;
      turn.external_id = `turn-${idx}`;
    });

    const children = Array.from(childrenByExternalId.values());
    linkChildrenToAnchors(stitchedTurns, children);

    const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
    const projectPath = dbProjectPath || inferredProjectPath || null;
    const title = thread.title?.trim()
      || sanitizeSessionShortTitle(stitchedTurns[0]?.user_text)
      || "CodeBuddy 会话";
    const delegated = isDelegatedThread(thread);
    const session = {
      external_id: threadExternalId,
      title,
      project_path: projectPath,
      started_at: stitchedTurns[0]?.started_at ?? thread.createdAt ?? null,
      updated_at: stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt ?? null,
      source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
      source_fingerprint: appendPolicyFingerprint(computeVersionToken(thread, resolvedSegments, subagents, dbProjectPath)),
      execution_origin: origin,
      execution_purpose: delegated
        ? JSON.stringify({
          kind: "delegate_task",
          parent_external_id: thread.parentThreadId ? makeT3CodeExternalId(thread.parentThreadId) : null,
          parent_turn_index: null,
          agent_role: null,
          spawn_anchor: null,
          delegated_from: thread.delegatedFrom ?? null,
          parent_thread_id: thread.parentThreadId ?? null,
          relationship_to_parent: thread.relationshipToParent ?? null,
        })
        : origin,
      user_visible: true,
      turns: stitchedTurns,
    };
    return syncChildParentTurnIndices([session, ...children].map((entry) => finalizeSessionPayload(entry)));
  }

  function readSession({ sourceLocation = null, sessionId = null, sourceLocator = null } = {}) {
    const parsedLocator = parseT3CodeLocator(sourceLocator);
    const parsedId = parseT3CodeExternalId(sessionId);
    const threadId = parsedLocator?.threadId ?? parsedId?.threadId ?? null;
    const subagentId = parsedLocator?.subagentId ?? parsedId?.subagentId ?? null;
    if (!threadId) return [];

    const state = loadState(resolveActiveSource(sourceLocation, parsedLocator?.dbPath));
    if (!state) return [];
    const thread = state.threadMap.get(threadId);
    if (!thread) return [];
    if (isExcludedThread(thread)) return [];

    const sessions = readThread(thread, state);
    if (!subagentId) return sessions;
    const targetId = makeT3CodeExternalId(threadId, subagentId);
    const target = sessions.find((entry) => entry.external_id === targetId);
    return target ? [target] : [];
  }

  function listSessions({ sourceLocation = null } = {}) {
    const state = loadState(resolveActiveSource(sourceLocation));
    if (!state) return [];
    const descriptors = [];
    for (const thread of state.threads) {
      if (isExcludedThread(thread)) continue;
      const { resolvedSegments, subagents } = locateThread(thread, state);
      // 至少一段原生会话文件可定位才产出描述符，避免 list 有、read 空的幽灵会话。
      if (!resolvedSegments.some((segment) => segment.located?.filePath)) continue;
      const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
      descriptors.push({
        external_id: makeT3CodeExternalId(thread.threadId),
        title: thread.title?.trim() || undefined,
        updated_at: thread.updatedAt ?? thread.createdAt ?? new Date().toISOString(),
        source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
        version_token: appendPolicyFingerprint(computeVersionToken(thread, resolvedSegments, subagents, dbProjectPath)),
      });
      for (const sub of subagents) {
        descriptors.push({
          external_id: makeT3CodeExternalId(thread.threadId, sub.childId),
          updated_at: new Date(sub.mtimeMs || Date.now()).toISOString(),
          source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath, sub.childId),
          version_token: appendPolicyFingerprint(sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${sub.size}\0${sub.mtimeMs}`)),
        });
      }
    }
    return descriptors;
  }

  return {
    id: T3CODE_PREFIX.slice(0, -1),
    listSessions,
    readSession,
  };
}
