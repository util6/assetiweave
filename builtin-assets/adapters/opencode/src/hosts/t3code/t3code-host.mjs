import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { createHash } from "node:crypto";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";
import { sleepSync } from "../../lib/sqlite.mjs";
import { CONTENT_CARD_SCHEMA_VERSION, compactObject, emitWarning, normalizeTimestamp, sanitizeSessionShortTitle, sessionVersionToken } from "../../lib/protocol.mjs";
import { readSession as readNativeSession } from "../opencode/opencode-host.mjs";
import { collectOpencodeDataDbs } from "./instances.mjs";
import { createNativeLocator } from "./native-locator.mjs";
import {
  alignCleanUserMessages,
  buildT3CodeDelegatePurpose,
  matchSegmentTurnMeta,
  sortProviderTurns,
  unwrapT3CodePromptText,
} from "./prompt-unwrap.mjs";
import { isImportThread, readOpencodeThreads, readOpencodeUserMessages } from "./schema-db.mjs";
import { resolveDefaultT3CodeSource, resolveT3CodeSourceFromLocation } from "./source-resolve.mjs";

const T3CODE_PREFIX = "t3code:";
const ORIGIN = "opencode-t3code";
const MAX_STABLE_READ_ATTEMPTS = 3;
const STABLE_READ_RETRY_DELAY_MS = 25;

export function makeT3CodeExternalId(threadId, subagentId = null) {
  return subagentId ? `${T3CODE_PREFIX}${threadId}:subagent:${subagentId}` : `${T3CODE_PREFIX}${threadId}`;
}

export function makeT3CodeLocator(threadId, dbPath, subagentId = null) {
  const sub = subagentId ? `/subagent/${encodeURIComponent(subagentId)}` : "";
  return `t3code://thread/${encodeURIComponent(threadId)}${sub}?db=${encodeURIComponent(expandPath(dbPath) ?? dbPath)}`;
}

export function parseT3CodeExternalId(externalId) {
  if (typeof externalId !== "string" || !externalId.startsWith(T3CODE_PREFIX)) return null;
  const rest = externalId.slice(T3CODE_PREFIX.length);
  const subIdx = rest.indexOf(":subagent:");
  if (subIdx >= 0) {
    return { threadId: rest.slice(0, subIdx), subagentId: rest.slice(subIdx + ":subagent:".length) || null };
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

function sha256(parts) {
  return createHash("sha256").update(parts.join("\0")).digest("hex");
}

function compareAscii(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

function segmentKey(segment) {
  return `${segment.providerInstanceId ?? ""}::${segment.nativeSessionId}`;
}

function importBaseOf(thread) {
  if (!isImportThread(thread)) return null;
  const match = String(thread?.threadId ?? "").match(/^import:[^:]+:(.+)$/);
  return match ? match[1] : null;
}

/**
 * 导入线程的续聊段：只有导入基座段仍绑定在该线程上时，其余原生段才算 T3 新增的续聊段；
 * 基座段永远归原生宿主所有。已删除的导入线程不会产出任何 T3 会话，其续聊段仍被屏蔽，不会复活。
 */
function threadSegments(thread) {
  const segments = thread?.segments ?? [];
  if (!isImportThread(thread)) return segments;
  const base = importBaseOf(thread);
  if (!base) return [];
  const basePresent = segments.some((segment) => String(segment.nativeSessionId) === base);
  if (!basePresent) return [];
  return segments.filter((segment) => String(segment.nativeSessionId) !== base);
}

function groupSegments(segments) {
  const ordered = sortProviderTurns(segments);
  const groups = [];
  for (const segment of ordered) {
    const prev = groups.at(-1);
    if (prev && segmentKey(prev) === segmentKey(segment)) {
      prev.turnMeta.push(segment);
    } else {
      groups.push({
        nativeSessionId: segment.nativeSessionId,
        providerInstanceId: segment.providerInstanceId,
        turnMeta: [segment],
      });
    }
  }
  return groups;
}

function sliceSegmentTurns(segTurns, group, usageCount, consumed) {
  if ((usageCount.get(segmentKey(group)) ?? 1) <= 1) return segTurns;
  const offset = consumed.get(segmentKey(group)) ?? 0;
  const sliced = segTurns.slice(offset, offset + group.turnMeta.length);
  consumed.set(segmentKey(group), offset + sliced.length);
  return sliced;
}

function buildDelegatePurpose(thread) {
  return buildT3CodeDelegatePurpose(thread.delegation, makeT3CodeExternalId);
}

function computeVersionToken(thread, resolvedSegments, childRows, dbProjectPath) {
  const segmentParts = resolvedSegments.map((segment) => {
    if (!segment.located) return `missing:${segment.nativeSessionId}`;
    const version = segment.located.row
      ? `${segment.located.row.message_version ?? 0}:${segment.located.row.part_version ?? 0}:${segment.located.row.updated_at ?? ""}`
      : "0:0:";
    return `${segment.located.dbPath}:${segment.nativeSessionId}:${version}`;
  });
  const childParts = childRows
    .map((row) => `${row.id}:${row.updated_at ?? ""}:${row.message_version ?? 0}:${row.part_version ?? 0}`)
    .sort(compareAscii);
  return sha256([
    CONTENT_CARD_SCHEMA_VERSION,
    thread.updatedAt ?? "",
    thread.title ?? "",
    thread.archivedAt ?? "",
    thread.deletedAt ?? "",
    dbProjectPath ?? "",
    buildDelegatePurpose(thread) ?? "",
    ...segmentParts,
    ...childParts,
  ]);
}

function remapAnchorMetadata(turns, idMap) {
  for (const turn of turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (part?.kind !== "subagent" || typeof part.metadata_json !== "string") continue;
      try {
        const metadata = JSON.parse(part.metadata_json);
        const nativeChildId = metadata?.child_external_id;
        if (nativeChildId && idMap.has(String(nativeChildId))) {
          metadata.child_external_id = idMap.get(String(nativeChildId));
          part.metadata_json = JSON.stringify(metadata);
        }
      } catch {}
    }
  }
}

function remapChild(child, threadId, threadExternalId) {
  const nativeChildId = String(child.external_id);
  let purpose = {};
  try {
    const parsed = JSON.parse(child.execution_purpose ?? "{}");
    purpose = compactObject({
      parent_external_id: threadExternalId,
      parent_turn_index: parsed.parent_turn_index ?? null,
      agent_role: parsed.agent_role ?? null,
      spawn_anchor: parsed.spawn_anchor ?? null,
    });
  } catch {
    purpose = compactObject({ parent_external_id: threadExternalId });
  }
  return {
    ...child,
    external_id: makeT3CodeExternalId(threadId, nativeChildId),
    execution_origin: "subagent",
    execution_purpose: JSON.stringify(purpose),
    user_visible: false,
    turns: Array.isArray(child.turns)
      ? child.turns.map(({ prompt_kind: _kind, prompt_tag: _tag, ...rest }) => rest)
      : child.turns,
  };
}

export function createT3CodeHost() {
  const states = new Map();

  function loadState(source) {
    if (!source) return null;
    if (states.has(source.dbPath)) return states.get(source.dbPath);
    const threads = readOpencodeThreads(source.dbPath);
    const dataDbs = collectOpencodeDataDbs(source.stateRoot);
    const locator = createNativeLocator(dataDbs);
    const state = {
      source,
      threads,
      threadMap: new Map(threads.map((thread) => [thread.threadId, thread])),
      locator,
      claims: null,
    };
    states.set(source.dbPath, state);
    return state;
  }

  function activeSource(sourceLocation, locatorDbPath = null) {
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

  function resolveThread(thread, state, { fresh = false } = {}) {
    const groups = groupSegments(threadSegments(thread));
    const locatedBySession = new Map();
    const resolvedSegments = groups.map((group) => {
      const key = String(group.nativeSessionId);
      if (!locatedBySession.has(key)) {
        locatedBySession.set(
          key,
          fresh ? state.locator.locateFresh(group.nativeSessionId) : state.locator.locate(group.nativeSessionId),
        );
      }
      return {
        ...group,
        located: locatedBySession.get(key),
      };
    });
    const childRows = [];
    const seen = new Set();
    const seenParents = new Set();
    for (const segment of resolvedSegments) {
      const parentKey = String(segment.nativeSessionId);
      if (seenParents.has(parentKey)) continue;
      seenParents.add(parentKey);
      const children = fresh
        ? state.locator.childrenOfFresh(segment.nativeSessionId, segment.located)
        : state.locator.childrenOf(segment.nativeSessionId);
      for (const row of children) {
        const id = String(row.id);
        if (seen.has(id)) continue;
        seen.add(id);
        childRows.push(row);
      }
    }
    return { resolvedSegments, childRows };
  }

  function readThreadOnce(thread, state, resolvedSegments) {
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
    const childIdMap = new Map();
    const missingNativeIds = [];
    let inferredProjectPath = null;
    let resolvedCount = 0;

    for (const segment of resolvedSegments) {
      if (!segment.located) {
        missingNativeIds.push(segment.nativeSessionId);
        continue;
      }
      let bundle = [];
      try {
        bundle = readNativeSession({ sourceLocation: segment.located.dbPath, sessionId: segment.nativeSessionId });
      } catch {
        continue;
      }
      if (!bundle.length) continue;
      resolvedCount += 1;
      const segTurns = sliceSegmentTurns(bundle[0].turns, segment, usageCount, consumed);
      const alignedMeta = matchSegmentTurnMeta(segTurns, segment.turnMeta);
      for (let idx = 0; idx < segTurns.length; idx += 1) {
        stitchedTurns.push(segTurns[idx]);
        stitchedMeta.push(alignedMeta[idx]);
      }
      inferredProjectPath ??= bundle[0].project_path ?? null;
      for (const child of bundle.slice(1)) {
        const nativeChildId = String(child.external_id);
        if (!childIdMap.has(nativeChildId)) {
          childIdMap.set(nativeChildId, makeT3CodeExternalId(thread.threadId, nativeChildId));
        }
        const remapped = remapChild(child, thread.threadId, threadExternalId);
        if (!childrenByExternalId.has(remapped.external_id)) {
          childrenByExternalId.set(remapped.external_id, remapped);
        }
      }
    }

    return {
      threadExternalId,
      stitchedTurns,
      stitchedMeta,
      childrenByExternalId,
      childIdMap,
      missingNativeIds,
      inferredProjectPath,
      resolvedCount,
    };
  }

  function readThread(thread, state) {
    const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
    let snapshot = resolveThread(thread, state);
    let versionToken = computeVersionToken(thread, snapshot.resolvedSegments, snapshot.childRows, dbProjectPath);
    let readResult = null;

    for (let attempt = 0; attempt < MAX_STABLE_READ_ATTEMPTS; attempt += 1) {
      readResult = readThreadOnce(thread, state, snapshot.resolvedSegments);
      if (readResult.resolvedCount === 0 || readResult.stitchedTurns.length === 0) {
        for (const missingId of readResult.missingNativeIds) {
          emitWarning(`T3 Code thread ${thread.threadId} missing native OpenCode database row for ${missingId}`);
        }
        return [];
      }
      const after = resolveThread(thread, state, { fresh: true });
      const versionAfter = computeVersionToken(thread, after.resolvedSegments, after.childRows, dbProjectPath);
      if (versionAfter === versionToken) {
        versionToken = versionAfter;
        break;
      }
      // 读取期间本会话发生并发写入：短退避重读，仍未收敛时如实携带最新 versionAfter 交由契约拒收。
      snapshot = after;
      versionToken = versionAfter;
      if (attempt < MAX_STABLE_READ_ATTEMPTS - 1) {
        sleepSync(STABLE_READ_RETRY_DELAY_MS * (attempt + 1));
      }
    }

    for (const missingId of readResult.missingNativeIds) {
      emitWarning(`T3 Code thread ${thread.threadId} missing native OpenCode database row for ${missingId}`);
    }

    const { threadExternalId, stitchedTurns, stitchedMeta, childrenByExternalId, childIdMap, inferredProjectPath } = readResult;
    let dbMessages = [];
    try {
      dbMessages = readOpencodeUserMessages(state.source.dbPath, thread.threadId);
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
    remapAnchorMetadata(stitchedTurns, childIdMap);

    const projectPath = dbProjectPath || inferredProjectPath || null;
    const title = thread.title?.trim()
      || sanitizeSessionShortTitle(stitchedTurns[0]?.user_text)
      || "OpenCode 会话";
    const mainSession = {
      external_id: threadExternalId,
      title,
      project_path: projectPath,
      started_at: normalizeTimestamp(stitchedTurns[0]?.started_at ?? thread.createdAt) ?? null,
      updated_at: normalizeTimestamp(stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt) ?? null,
      source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
      source_fingerprint: appendPolicyFingerprint(versionToken),
      execution_origin: ORIGIN,
      execution_purpose: buildDelegatePurpose(thread),
      user_visible: true,
      turns: stitchedTurns,
    };
    return [mainSession, ...childrenByExternalId.values()];
  }

  function claimedNativeIds({ sourceLocation = null } = {}) {
    const state = loadState(activeSource(sourceLocation));
    if (!state) return new Set();
    if (state.claims) return state.claims;
    state.locator.preloadAll();
    const claims = new Set();
    for (const thread of state.threads) {
      if (thread.creationSource === "provider" && thread.relationshipToParent === "subagent") continue;
      const segments = threadSegments(thread);
      // 纯导入线程的基座段保持原生归属；只有真正新增的续聊段（及其子会话）才纳入认领。
      if (isImportThread(thread) && segments.length === 0) continue;
      for (const segment of segments) {
        if (!segment.nativeSessionId) continue;
        claims.add(String(segment.nativeSessionId));
        for (const child of state.locator.childrenOf(segment.nativeSessionId)) {
          claims.add(String(child.id));
        }
      }
    }
    state.claims = claims;
    return claims;
  }

  function listSessions({ sourceLocation = null } = {}) {
    const state = loadState(activeSource(sourceLocation));
    if (!state) return [];
    state.locator.preloadAll();
    const descriptors = [];
    for (const thread of state.threads) {
      if (thread.deletedAt) continue;
      if (threadSegments(thread).length === 0) continue;
      const { resolvedSegments, childRows } = resolveThread(thread, state);
      const dbProjectPath = thread.worktreePath || thread.workspaceRoot || null;
      descriptors.push({
        external_id: makeT3CodeExternalId(thread.threadId),
        title: thread.title?.trim() || undefined,
        updated_at: normalizeTimestamp(thread.updatedAt ?? thread.createdAt) ?? new Date().toISOString(),
        source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
        version_token: appendPolicyFingerprint(computeVersionToken(thread, resolvedSegments, childRows, dbProjectPath)),
      });
      for (const child of childRows) {
        descriptors.push({
          external_id: makeT3CodeExternalId(thread.threadId, String(child.id)),
          updated_at: child.updated_at == null ? new Date().toISOString() : (normalizeTimestamp(child.updated_at) ?? String(child.updated_at)),
          source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath, String(child.id)),
          version_token: appendPolicyFingerprint(sessionVersionToken(child)),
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
    if (!threadId) return [];

    const state = loadState(activeSource(sourceLocation, parsedLocator?.dbPath));
    if (!state) return [];
    const thread = state.threadMap.get(threadId);
    if (!thread || thread.deletedAt) return [];
    if (threadSegments(thread).length === 0) return [];

    const sessions = readThread(thread, state);
    if (!subagentId) return sessions;
    const targetId = makeT3CodeExternalId(threadId, subagentId);
    const target = sessions.find((entry) => entry.external_id === targetId);
    return target ? [target] : [];
  }

  return { id: "t3code", claimedNativeIds, listSessions, readSession };
}
