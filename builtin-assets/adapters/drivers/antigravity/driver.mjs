/**
 * @file Antigravity pure-source embedded JS driver (ADR-0030).
 * Zero node:* imports, zero JS Protobuf wire decoding, zero SQL hex() workarounds,
 * zero vendored cleaning/ or wrappers/ copies, zero AionUI code inside driver.
 */
import {
  convergePlanChecklistParts,
  deduplicateEditPartsWithFileChange,
} from "./cards/plan-and-question.mjs";
import {
  listNativeSessions,
  readNativeDescriptorForId,
  readNativeSessionBundle,
  readNativeSessions,
} from "./host.mjs";
import {
  ANTIGRAVITY_T3CODE_BINDING,
  getRememberedSource,
  rememberActiveSource,
} from "./bindings/t3code.mjs";

export { ANTIGRAVITY_T3CODE_BINDING as t3codeBinding };
export const bindings = Object.freeze({ t3code: ANTIGRAVITY_T3CODE_BINDING });

function claimedSetFrom(params, context) {
  const list = Array.isArray(params?.claimed_native_ids)
    ? params.claimed_native_ids
    : (Array.isArray(context?.claimed_native_ids) ? context.claimed_native_ids : []);
  return list.filter((id) => typeof id === "string" && id.trim());
}

export function probe(_host, _context) {
  return { session_count: 0 };
}

export function listSessions(host, source, context) {
  if (!source || typeof source !== "object") {
    throw new Error("source is required");
  }
  rememberActiveSource(source);
  const descriptors = listNativeSessions(host, source, claimedSetFrom(null, context));
  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, context) {
  if (!source || typeof source !== "object") {
    throw new Error("source is required");
  }
  rememberActiveSource(source);
  const safeParams = params && typeof params === "object" ? params : {};
  const { sessions, skipped } = readNativeSessions(
    host,
    source,
    safeParams,
    claimedSetFrom(safeParams, context),
  );
  return {
    sessions,
    skipped_sessions: skipped,
    append_policy_fingerprint: true,
  };
}

export function readNativeDescriptor(host, ref) {
  return readNativeDescriptorForId(host, getRememberedSource(), ref?.nativeSessionId ?? null);
}

export function readNativeSession(host, ref) {
  return readNativeSessionBundle(host, getRememberedSource(), ref);
}

export function beforeClean(session, _ctx) {
  if (!session || typeof session !== "object") return session;
  deduplicateEditPartsWithFileChange(session);
  convergePlanChecklistParts(session);
  return session;
}

export function afterClean(session, _ctx) {
  if (!session || typeof session !== "object") return session;
  return session;
}
