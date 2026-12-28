/**
 * @file Unified T3 Code ADE wrapper (`kind: "wrapper"`).
 * Handles claiming native IDs, delegating raw session extraction to target native drivers
 * via `delegate.readNativeSession`, stitching multi-segment threads, remapping subagents,
 * and preserving strict attribution under the underlying native driver ID.
 */
import {
  alignCleanUserMessages,
  buildT3CodeDelegatePurpose,
  matchSegmentTurnMeta,
  sortProviderTurns,
  t3CodeLineageVersionParts,
  unwrapT3CodePromptText,
} from "./alignment.mjs";
import { resolveT3CodeSource } from "./schema-db.mjs";
import { loadClaimedNativeIds, loadThreads, loadUserMessages } from "./thread-query.mjs";

const T3CODE_PREFIX = "t3code:";
const SUBAGENT_MARKER = ":subagent:";

export const DEFAULT_T3CODE_BINDINGS = Object.freeze({
  codex: {
    driverId: "codex",
    providerNames: ["codex"],
    driverNames: ["codex"],
    instanceIds: [],
    homeEnvKeys: ["CODEX_HOME"],
  },
  "claude-code": {
    driverId: "claude-code",
    providerNames: ["claude", "claudeAgent"],
    driverNames: ["claude", "claudeAgent"],
    instanceIds: [],
    homeEnvKeys: ["CLAUDE_CONFIG_DIR"],
    preferThreadNativeId: true,
  },
  antigravity: {
    driverId: "antigravity",
    providerNames: ["antigravity"],
    driverNames: ["antigravity"],
    instanceIds: [],
    homeEnvKeys: [],
  },
  opencode: {
    driverId: "opencode",
    providerNames: ["opencode"],
    driverNames: ["opencode"],
    instanceIds: [],
    homeEnvKeys: ["OPENCODE_DATA_DIR", "XDG_DATA_HOME"],
    preferThreadNativeId: true,
  },
  codebuddy: {
    driverId: "codebuddy",
    providerNames: ["acpRegistry"],
    driverNames: ["acpRegistry"],
    instanceIds: ["workbuddy", "codebuddy"],
    homeEnvKeys: ["WORKBUDDY_CONFIG_DIR", "CODEBUDDY_CONFIG_DIR"],
  },
});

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

function makeT3CodeLocator(host, threadId, dbPath = null, subagentId = null) {
  const sub = subagentId ? `/subagent/${encodeURIComponent(subagentId)}` : "";
  const query = dbPath ? `?db=${encodeURIComponent(host.path.toPortable(dbPath))}` : "";
  return `t3code://thread/${encodeURIComponent(threadId)}${sub}${query}`;
}

function resolveBinding(targetDriverId, source, context) {
  const base = DEFAULT_T3CODE_BINDINGS[targetDriverId] || {
    driverId: targetDriverId,
    providerNames: [targetDriverId],
    driverNames: [targetDriverId],
    instanceIds: [],
    homeEnvKeys: [],
  };
  const override = context?.binding || context?.t3codeBinding || source?.config?.t3codeBinding || null;
  return override && typeof override === "object"
    ? { ...base, ...override, driverId: targetDriverId }
    : base;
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

/** Imported threads only own continuation segments added inside T3; `importBase` stays native. */
function selectSegments(thread) {
  const turns = thread.isImport && thread.importBase
    ? thread.nativeTurns.filter((turn) => turn.nativeSessionId !== thread.importBase)
    : thread.nativeTurns;
  return groupNativeSegments(turns);
}

function computeVersionToken(host, thread, segments) {
  const parts = [
    "t3code-v1",
    thread.updatedAt ?? "",
    thread.title ?? "",
    thread.archivedAt ?? "",
    thread.worktreePath ?? "",
    thread.providerInstanceId ?? "",
    ...t3CodeLineageVersionParts(thread.delegation),
  ];
  for (const seg of segments) {
    parts.push(`seg:${seg.nativeSessionId}:${seg.turnMeta.length}`);
  }
  return host.sha256(parts.join("\0"));
}

function normalizeDelegatedBundle(raw) {
  if (!raw) return { root: null, children: [] };
  if (Array.isArray(raw.sessions)) {
    const [first, ...rest] = raw.sessions;
    return { root: first || null, children: rest };
  }
  if (raw.root && typeof raw.root === "object") {
    return {
      root: raw.root,
      children: Array.isArray(raw.children) ? raw.children : [],
    };
  }
  return { root: raw, children: [] };
}

function sliceSegmentTurns(segTurns, segment, usageCount, consumedTurns) {
  if ((usageCount.get(segment.nativeSessionId) ?? 1) <= 1) return segTurns;
  const offset = consumedTurns.get(segment.nativeSessionId) ?? 0;
  const sliced = segTurns.slice(offset, offset + segment.turnMeta.length);
  consumedTurns.set(segment.nativeSessionId, offset + sliced.length);
  return sliced;
}

function remapChildren(childEntries, rootNativeIds, mainId, targetDriverId) {
  const childNativeIds = new Set(childEntries.map((c) => String(c.external_id)));
  const t3ChildId = (id) => `${mainId}${SUBAGENT_MARKER}${id}`;
  const mapParent = (parentId) => {
    if (parentId == null) return null;
    const val = String(parentId);
    if (rootNativeIds.has(val)) return mainId;
    if (childNativeIds.has(val)) return t3ChildId(val);
    return mainId;
  };
  const sessions = [];
  for (const child of childEntries) {
    const cloned = { ...child };
    cloned.external_id = t3ChildId(String(child.external_id));
    cloned.user_visible = false;
    cloned.adapter_id = targetDriverId;
    if (typeof cloned.execution_purpose === "string") {
      try {
        const purpose = JSON.parse(cloned.execution_purpose);
        if (purpose && typeof purpose === "object" && !Array.isArray(purpose)) {
          if (Object.prototype.hasOwnProperty.call(purpose, "parent_external_id")) {
            purpose.parent_external_id = mapParent(purpose.parent_external_id);
          }
          cloned.execution_purpose = JSON.stringify(purpose);
        }
      } catch {}
    }
    sessions.push(cloned);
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
        if (metadata?.child_external_id && childNativeIds.has(String(metadata.child_external_id))) {
          metadata.child_external_id = t3ChildId(String(metadata.child_external_id));
          part.metadata_json = JSON.stringify(metadata);
        }
      }
    }
  }
}

function sanitizeShortTitle(text) {
  const cleaned = String(text ?? "").replace(/\s+/g, " ").trim();
  if (!cleaned) return null;
  return cleaned.length > 80 ? cleaned.slice(0, 80).trimEnd() : cleaned;
}

function readSingleThread(host, t3Source, thread, subagentId, delegate, targetDriverId) {
  const segments = selectSegments(thread);
  if (segments.length === 0) return { sessions: [], skipReason: "no_segments" };

  const mainId = makeT3CodeExternalId(thread.threadId);
  const usageCount = new Map();
  for (const seg of segments) {
    usageCount.set(seg.nativeSessionId, (usageCount.get(seg.nativeSessionId) ?? 0) + 1);
  }
  const consumedTurns = new Map();
  const stitchedTurns = [];
  const turnMeta = [];
  const childEntries = [];
  const childSeen = new Set();
  const rootNativeIds = new Set();
  let inferredProject = null;
  let resolvedSegments = 0;

  for (const seg of segments) {
    const raw = delegate.readNativeSession(seg.nativeSessionId, {
      providerInstanceId: seg.providerInstanceId,
      threadId: thread.threadId,
      t3StateRoot: t3Source.stateRoot,
    });
    const { root, children } = normalizeDelegatedBundle(raw);
    if (!root) {
      host.warn(`T3 Code thread ${thread.threadId} missing native ${targetDriverId} session ${seg.nativeSessionId}`);
      continue;
    }
    resolvedSegments += 1;
    rootNativeIds.add(String(root.external_id || seg.nativeSessionId));

    const segTurns = sliceSegmentTurns(
      Array.isArray(root.turns) ? root.turns : [],
      seg,
      usageCount,
      consumedTurns,
    );
    const alignedMeta = matchSegmentTurnMeta(segTurns, seg.turnMeta);
    for (let i = 0; i < segTurns.length; i += 1) {
      stitchedTurns.push({ ...segTurns[i] });
      turnMeta.push(alignedMeta[i]);
    }
    inferredProject ??= root.project_path || null;

    for (const child of children) {
      const childId = String(child?.external_id || "");
      if (!childId || childSeen.has(childId)) continue;
      childSeen.add(childId);
      childEntries.push(child);
    }
  }

  if (resolvedSegments === 0 || stitchedTurns.length === 0) {
    return {
      sessions: [],
      skipReason: resolvedSegments === 0 ? "missing_native_files" : "no_turns",
    };
  }

  if (subagentId) {
    const remapped = remapChildren(childEntries, rootNativeIds, mainId, targetDriverId);
    const targetId = makeT3CodeExternalId(thread.threadId, subagentId);
    const found = remapped.sessions.find((s) => s.external_id === targetId);
    if (!found) return { sessions: [], skipReason: "missing_native_files" };
    found.source_locator = makeT3CodeLocator(host, thread.threadId, t3Source.dbPath, subagentId);
    remapAnchorParts([found], remapped.childNativeIds, remapped.t3ChildId);
    return { sessions: [found], skipReason: null };
  }

  for (const turn of stitchedTurns) {
    if (turn?.prompt_kind === "system") continue;
    const cleaned = unwrapT3CodePromptText(turn.user_text);
    if (cleaned) turn.user_text = cleaned;
  }
  const userMessages = loadUserMessages(host, t3Source.dbPath, thread.threadId);
  alignCleanUserMessages(stitchedTurns, turnMeta, userMessages);
  stitchedTurns.forEach((turn, idx) => {
    turn.turn_index = idx;
    turn.external_id = `turn-${idx}`;
  });

  const mainSession = {
    external_id: mainId,
    adapter_id: targetDriverId,
    title: thread.title || sanitizeShortTitle(stitchedTurns[0]?.user_text) || null,
    project_path: thread.worktreePath || thread.workspaceRoot || inferredProject || null,
    started_at: stitchedTurns[0]?.started_at ?? thread.createdAt ?? null,
    updated_at: stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt ?? null,
    source_locator: makeT3CodeLocator(host, thread.threadId, t3Source.dbPath),
    source_fingerprint: computeVersionToken(host, thread, segments),
    user_visible: true,
    execution_origin: `${targetDriverId}-t3code`,
    execution_purpose: buildT3CodeDelegatePurpose(thread.delegation, makeT3CodeExternalId),
    turns: stitchedTurns,
  };

  const remapped = remapChildren(childEntries, rootNativeIds, mainId, targetDriverId);
  remapAnchorParts([mainSession, ...remapped.sessions], remapped.childNativeIds, remapped.t3ChildId);
  return { sessions: [mainSession, ...remapped.sessions], skipReason: null };
}

export function probe(_host, _context) {
  return { ok: true };
}

export function collectClaimedNativeIds(host, targetDriverId, source, context = null) {
  const binding = resolveBinding(targetDriverId, source, context);
  const t3Source = resolveT3CodeSource(host, source, binding);
  if (!t3Source) return [];
  return [...loadClaimedNativeIds(host, t3Source.dbPath, binding)];
}

export function listSessions(host, source, _delegate, context) {
  const targetDriverId = context?.target_driver_id || context?.adapter_id;
  if (!targetDriverId) throw new Error("t3code wrapper requires target_driver_id");
  const binding = resolveBinding(targetDriverId, source, context);
  const t3Source = resolveT3CodeSource(host, source, binding);
  if (!t3Source) return { descriptors: [], snapshot_complete: false };

  const descriptors = [];
  for (const thread of loadThreads(host, t3Source.dbPath, binding, { includeImport: true })) {
    const segments = selectSegments(thread);
    if (segments.length === 0) continue;
    const versionToken = computeVersionToken(host, thread, segments);
    descriptors.push({
      external_id: makeT3CodeExternalId(thread.threadId),
      updated_at: thread.updatedAt ?? thread.createdAt ?? null,
      source_locator: makeT3CodeLocator(host, thread.threadId, t3Source.dbPath),
      version_token: versionToken,
    });
  }
  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, delegate, context) {
  const targetDriverId = context?.target_driver_id || context?.adapter_id;
  if (!targetDriverId) throw new Error("t3code wrapper requires target_driver_id");
  const binding = resolveBinding(targetDriverId, source, context);
  const t3Source = resolveT3CodeSource(host, source, binding);
  if (!t3Source) return { sessions: [], skipped_sessions: [] };

  const requestedId = params?.session_id ?? null;
  if (requestedId) {
    const parsed = parseT3CodeExternalId(requestedId);
    if (!parsed) return { sessions: [], skipped_sessions: [] };
    const thread = loadThreads(host, t3Source.dbPath, binding, {
      threadId: parsed.threadId,
      includeDeleted: false,
      includeImport: true,
    }).find((candidate) => candidate.threadId === parsed.threadId);
    if (!thread) {
      return { sessions: [], skipped_sessions: [{ external_id: requestedId, reason: "not_found" }] };
    }
    const { sessions, skipReason } = readSingleThread(
      host,
      t3Source,
      thread,
      parsed.subagentId,
      delegate,
      targetDriverId,
    );
    return {
      sessions,
      skipped_sessions: skipReason ? [{ external_id: requestedId, reason: skipReason }] : [],
      append_policy_fingerprint: true,
    };
  }

  const sessions = [];
  const skipped = [];
  const seen = new Set();
  for (const thread of loadThreads(host, t3Source.dbPath, binding, { includeImport: true })) {
    const { sessions: threadSessions, skipReason } = readSingleThread(
      host,
      t3Source,
      thread,
      null,
      delegate,
      targetDriverId,
    );
    if (skipReason) {
      skipped.push({ external_id: makeT3CodeExternalId(thread.threadId), reason: skipReason });
      continue;
    }
    for (const s of threadSessions) {
      if (seen.has(s.external_id)) continue;
      seen.add(s.external_id);
      sessions.push(s);
    }
  }
  return {
    sessions,
    skipped_sessions: skipped,
    append_policy_fingerprint: true,
  };
}
