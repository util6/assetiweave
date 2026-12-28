/**
 * @file Pure-source embedded JS driver for CodeBuddy & WorkBuddy (ADR-0030).
 * Zero `node:*` imports, zero vendored copies of `cleaning/` or `wrappers/t3code/`.
 */
import {
  buildSessionsFromFile,
  listNativeSessions,
  readNativeSessions,
} from "./host.mjs";
import {
  isExplicitT3StateSource,
  locateNativeSession,
  t3codeBinding,
} from "./bindings/t3code.mjs";

export { t3codeBinding };
export const bindings = Object.freeze({ t3code: t3codeBinding });

let lastSource = null;
let lastExplicitT3StateRoot = null;
const threadFlavorByThreadId = new Map();

function claimedSetFrom(params, context) {
  const list = Array.isArray(params?.claimed_native_ids)
    ? params.claimed_native_ids
    : (Array.isArray(context?.claimed_native_ids) ? context.claimed_native_ids : []);
  return new Set(list.filter((id) => typeof id === "string" && id.trim()));
}

function rememberSource(host, source) {
  lastSource = source && typeof source === "object" ? source : null;
  lastExplicitT3StateRoot = lastSource?.location
    ? isExplicitT3StateSource(host, lastSource.location)
    : null;
}

function stripSubagentPrefixForWrapper(bundle) {
  if (!bundle.length) return { root: null, children: [] };
  const [root, ...rawChildren] = bundle;
  const prefix = `${root.external_id}:subagent:`;
  const strip = (id) => (typeof id === "string" && id.startsWith(prefix) ? id.slice(prefix.length) : id);

  for (const turn of root.turns ?? []) {
    for (const part of turn.parts ?? []) {
      if (part?.kind !== "subagent" || typeof part.metadata_json !== "string") continue;
      try {
        const meta = JSON.parse(part.metadata_json);
        if (meta?.child_external_id) {
          meta.child_external_id = strip(meta.child_external_id);
          part.metadata_json = JSON.stringify(meta);
        }
      } catch {}
    }
  }
  const children = rawChildren.map((child) => ({
    ...child,
    external_id: strip(child.external_id),
  }));
  return { root, children };
}

export function probe(_host, _context) {
  return { session_count: 0 };
}

export function listSessions(host, source, context) {
  rememberSource(host, source);
  const skipNativeIds = claimedSetFrom(null, context);
  if (lastExplicitT3StateRoot) {
    return { descriptors: [], snapshot_complete: true, append_policy_fingerprint: true };
  }
  const descriptors = listNativeSessions(
    host,
    source?.location ?? null,
    source?.config ?? null,
    skipNativeIds,
  );
  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, context) {
  rememberSource(host, source);
  const safeParams = params && typeof params === "object" ? params : {};
  const skipNativeIds = claimedSetFrom(safeParams, context);
  if (lastExplicitT3StateRoot && !safeParams.source_locator) {
    return { sessions: [], skipped_sessions: [], append_policy_fingerprint: true };
  }
  const { sessions, skipped } = readNativeSessions(host, {
    sourceLocation: source?.location ?? null,
    sourceConfig: source?.config ?? null,
    sessionId: safeParams.session_id ?? null,
    sourceLocator: safeParams.source_locator ?? null,
    skipNativeIds,
  });
  return {
    sessions,
    skipped_sessions: skipped,
    append_policy_fingerprint: true,
  };
}

export function readNativeSession(host, ref) {
  const nativeSessionId = ref?.nativeSessionId ?? null;
  if (!nativeSessionId) return null;
  const explicitRoot = ref?.t3StateRoot || lastExplicitT3StateRoot || null;
  const located = locateNativeSession(
    host,
    nativeSessionId,
    lastSource,
    explicitRoot,
    ref?.providerInstanceId ?? null,
  );
  if (!located?.filePath) return null;
  if (ref?.threadId && located.platform && !threadFlavorByThreadId.has(ref.threadId)) {
    threadFlavorByThreadId.set(ref.threadId, located.platform);
  }
  const bundle = buildSessionsFromFile(host, located.filePath, {
    parentExternalId: nativeSessionId,
    mainExternalId: nativeSessionId,
  });
  if (!bundle.length) return null;
  return stripSubagentPrefixForWrapper(bundle);
}

/** Preserve WorkBuddy vs CodeBuddy flavor attribution on T3 Code threads. */
export function afterClean(session) {
  if (!session || typeof session !== "object") return session;
  if (session.execution_origin !== "codebuddy-t3code") return session;
  const ext = String(session.external_id ?? "");
  if (!ext.startsWith("t3code:")) return session;
  const rest = ext.slice("t3code:".length);
  const subIdx = rest.indexOf(":subagent:");
  const threadId = subIdx >= 0 ? rest.slice(0, subIdx) : rest;
  if (threadFlavorByThreadId.get(threadId) === "workbuddy") {
    session.execution_origin = "workbuddy-t3code";
  }
  return session;
}
