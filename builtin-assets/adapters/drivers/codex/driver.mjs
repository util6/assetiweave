/**
 * @file Pure-source embedded JS driver for Codex (ADR-0030).
 * Zero `node:*` imports, zero vendored copies of `cleaning/` or `wrappers/t3code/`.
 *
 * `beforeClean` runs Codex-specific `convergePlanChecklistParts` (ADR-0030 Scene 2
 * reference sample) before the shared 8-pass `cleaning/pipeline.mjs`.
 */
import {
  listNativeSessions,
  readNativeSessionBundle,
  readNativeSessions,
} from "./host.mjs";
import { convergePlanChecklistParts } from "./plan-convergence.mjs";
import {
  isExplicitT3StateSource,
  resolveCandidateNativeRoots,
  t3codeBinding,
} from "./bindings/t3code.mjs";

export { t3codeBinding };
export const bindings = Object.freeze({ t3code: t3codeBinding });

let lastSource = null;
let lastExplicitT3StateRoot = null;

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

/**
 * ADR-0030 Scene 2 hook: converge repeated `update_plan` checklist cards
 * to initial and final states inside the Codex driver without touching `cleaning/`.
 */
export function beforeClean(session) {
  convergePlanChecklistParts(session);
  return session;
}

export function probe(host, _context) {
  const { roots } = resolveCandidateNativeRoots(host, lastSource, lastExplicitT3StateRoot);
  if (!roots.length) return { session_count: 0 };
  return { session_count: listNativeSessions(host, roots, null).length };
}

export function listSessions(host, source, context) {
  rememberSource(host, source);
  const skipNativeIds = claimedSetFrom(null, context);
  if (lastExplicitT3StateRoot) {
    return { descriptors: [], snapshot_complete: true, append_policy_fingerprint: true };
  }
  const { roots } = resolveCandidateNativeRoots(host, source, null);
  const descriptors = listNativeSessions(host, roots, skipNativeIds);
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
  const { roots } = resolveCandidateNativeRoots(host, source, lastExplicitT3StateRoot);
  const { sessions, skipped } = readNativeSessions(host, roots, {
    sessionId: safeParams.session_id ?? null,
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
  const { roots, instances } = resolveCandidateNativeRoots(
    host,
    lastSource,
    explicitRoot,
  );
  const orderedRoots = [];
  if (ref?.providerInstanceId) {
    const matched = instances.filter((inst) => inst.instanceId === ref.providerInstanceId);
    for (const inst of matched) {
      if (!orderedRoots.includes(inst.home)) orderedRoots.push(inst.home);
    }
  }
  for (const root of roots) {
    if (!orderedRoots.includes(root)) orderedRoots.push(root);
  }
  return readNativeSessionBundle(host, orderedRoots, nativeSessionId);
}
