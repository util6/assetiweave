/**
 * @file OpenCode pure-source embedded JS driver (ADR-0030).
 * Zero node:* imports, zero vendored cleaning/ or wrappers/ copies.
 * Hooks OpenCode-specific OMO routing and explicit final-answer convergence via beforeClean/afterClean.
 */
import { markExplicitFinalAnswers } from "./final-answer.mjs";
import { applyOmoRoutingToSession } from "./omo-routing.mjs";
import {
  listNativeSessions,
  readNativeSessionBundle,
  readNativeSessions,
} from "./host.mjs";
import { OPENCODE_T3CODE_BINDING, rememberActiveSource } from "./bindings/t3code.mjs";

export const t3codeBinding = OPENCODE_T3CODE_BINDING;
export const bindings = Object.freeze({ t3code: OPENCODE_T3CODE_BINDING });

export function probe(_host, _context) {
  return { session_count: 0 };
}

export function listSessions(host, source, context) {
  if (!source || typeof source !== "object") {
    throw new Error("source is required");
  }
  rememberActiveSource(source);
  const descriptors = listNativeSessions(host, source, context);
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
  if (safeParams.session_id !== undefined && safeParams.session_id !== null && typeof safeParams.session_id !== "string") {
    throw new Error("params.session_id must be a string or null");
  }
  const sessions = readNativeSessions(host, source, safeParams, context);
  return {
    sessions,
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}

export function readNativeSession(host, ref) {
  return readNativeSessionBundle(host, ref);
}

export function beforeClean(session, _ctx) {
  if (!session || typeof session !== "object") return session;
  applyOmoRoutingToSession(session);
  if (Array.isArray(session.turns)) {
    for (const turn of session.turns) {
      markExplicitFinalAnswers(turn);
    }
  }
  return session;
}

export function afterClean(session, _ctx) {
  if (!session || typeof session !== "object") return session;
  if (Array.isArray(session.turns)) {
    for (const turn of session.turns) {
      markExplicitFinalAnswers(turn);
      if (session.execution_origin === "subagent") {
        delete turn.prompt_kind;
        delete turn.prompt_tag;
      }
    }
  }
  return session;
}
