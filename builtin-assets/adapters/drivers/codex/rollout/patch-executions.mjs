/**
 * @file Reconstruct canonical diffs from `patch_apply_end` and static nested `apply_patch` calls.
 */
import { canonicalLegacyApplyPatch, canonicalPatchChanges } from "./file-diff.mjs";
import { sourceExecutionId } from "./json-text.mjs";
import {
  exitCodeFromPayload,
  isToolResultPayload,
  outputTextFromPayload,
  statusFromPayload,
  toolNameFromPayload,
} from "./payload-fields.mjs";

export function readStaticJavaScriptString(source, start) {
  const quote = source[start];
  if (!["\"", "'", "`"].includes(quote)) return null;
  const chunks = [];
  let segStart = start + 1;
  let dynamic = false;
  for (let index = start + 1; index < source.length; index += 1) {
    const character = source[index];
    if (character === quote) {
      if (!dynamic && index > segStart) chunks.push(source.slice(segStart, index));
      return { value: dynamic ? null : chunks.join(""), end: index + 1 };
    }
    if (quote === "`" && character === "$" && source[index + 1] === "{") dynamic = true;
    if (character !== "\\") {
      if (quote !== "`" && (character === "\n" || character === "\r")) return null;
      continue;
    }

    if (!dynamic && index > segStart) chunks.push(source.slice(segStart, index));
    const escaped = source[index + 1];
    if (escaped == null) return null;
    index += 1;
    if (escaped === "\n") {
      segStart = index + 1;
      continue;
    }
    if (escaped === "\r") {
      if (source[index + 1] === "\n") index += 1;
      segStart = index + 1;
      continue;
    }
    const simpleEscape = {
      "0": "\0",
      b: "\b",
      f: "\f",
      n: "\n",
      r: "\r",
      t: "\t",
      v: "\v",
    }[escaped];
    if (simpleEscape != null) {
      if (!dynamic) chunks.push(simpleEscape);
      segStart = index + 1;
      continue;
    }
    if (escaped === "x") {
      const digits = source.slice(index + 1, index + 3);
      if (!/^[0-9a-f]{2}$/i.test(digits)) return null;
      if (!dynamic) chunks.push(String.fromCharCode(Number.parseInt(digits, 16)));
      index += 2;
      segStart = index + 1;
      continue;
    }
    if (escaped === "u") {
      const braced = source.slice(index + 1).match(/^\{([0-9a-f]{1,6})\}/i);
      if (braced) {
        if (!dynamic) chunks.push(String.fromCodePoint(Number.parseInt(braced[1], 16)));
        index += braced[0].length;
        segStart = index + 1;
        continue;
      }
      const digits = source.slice(index + 1, index + 5);
      if (!/^[0-9a-f]{4}$/i.test(digits)) return null;
      if (!dynamic) chunks.push(String.fromCharCode(Number.parseInt(digits, 16)));
      index += 4;
      segStart = index + 1;
      continue;
    }
    if (!dynamic) chunks.push(escaped);
    segStart = index + 1;
  }
  return null;
}

export function staticNestedApplyPatchInputs(value) {
  const source = String(value ?? "");
  const bindings = new Map();
  const patches = [];
  const declarationPattern = /(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*/y;
  const applyCallPattern = /tools\s*\.\s*apply_patch\s*\(\s*/y;
  const identifierPattern = /([A-Za-z_$][\w$]*)/y;
  for (let index = 0; index < source.length; index += 1) {
    if (source.startsWith("//", index)) {
      const lineEnd = source.indexOf("\n", index + 2);
      index = lineEnd < 0 ? source.length : lineEnd;
      continue;
    }
    if (source.startsWith("/*", index)) {
      const commentEnd = source.indexOf("*/", index + 2);
      index = commentEnd < 0 ? source.length : commentEnd + 1;
      continue;
    }
    if (["\"", "'", "`"].includes(source[index])) {
      const literal = readStaticJavaScriptString(source, index);
      if (literal) index = literal.end - 1;
      continue;
    }

    declarationPattern.lastIndex = index;
    const declaration = declarationPattern.exec(source);
    if (declaration) {
      const literalStart = declarationPattern.lastIndex;
      const literal = readStaticJavaScriptString(source, literalStart);
      if (typeof literal?.value === "string") bindings.set(declaration[1], literal.value);
      continue;
    }

    applyCallPattern.lastIndex = index;
    const applyCall = applyCallPattern.exec(source);
    if (!applyCall) continue;
    const argumentStart = applyCallPattern.lastIndex;
    const literal = readStaticJavaScriptString(source, argumentStart);
    identifierPattern.lastIndex = argumentStart;
    const identifier = literal ? null : identifierPattern.exec(source)?.[1] ?? null;
    const patch = literal?.value ?? (identifier ? bindings.get(identifier) : null);
    if (patch?.includes("*** Begin Patch") && patch.includes("*** End Patch")) {
      patches.push(patch);
    }
  }
  return patches;
}

export function patchResultFailed(payload) {
  const status = String(statusFromPayload(payload) ?? "").toLowerCase();
  const exitCode = exitCodeFromPayload(payload);
  const output = outputTextFromPayload(payload);
  return (exitCode != null && exitCode !== 0)
    || /^(?:error|failed|failure|cancelled|canceled|interrupted|timeout|timed_out)$/.test(status)
    || /(?:^|\n)Script failed(?:\n|$)|apply_patch (?:verification )?failed:/i.test(output);
}

export function createPatchExecutionTracker() {
  let projectPath = null;
  const patchInputs = new Map();
  const records = new Map();
  const failedPatchCallIds = new Set();
  const nestedPatchCallIds = new Set();
  const openNestedPatchCalls = [];
  const nestedPatchCallsByTurn = new Map();
  const nestedPatchTurnIds = new Map();

  return {
    get projectPath() {
      return projectPath;
    },
    records,
    nestedPatchCallIds,
    isTrackedPatchCall(callId) {
      return Boolean(callId && (patchInputs.has(callId) || nestedPatchCallIds.has(callId)));
    },
    onParsed(parsed) {
      const payload = parsed.payload ?? parsed;
      if (!projectPath && parsed.type === "session_meta" && typeof payload?.cwd === "string") {
        projectPath = payload.cwd;
      }
      const callId = sourceExecutionId(payload);
      const toolName = String(toolNameFromPayload(payload) ?? "").toLowerCase();
      if (callId && toolName === "apply_patch" && typeof payload.input === "string") {
        patchInputs.set(callId, payload.input);
      }
      if (
        callId
        && toolName === "exec"
        && typeof payload.input === "string"
        && /\btools\s*\.\s*apply_patch\s*\(/.test(payload.input)
      ) {
        const staticPatches = staticNestedApplyPatchInputs(payload.input);
        if (staticPatches.length > 0) patchInputs.set(callId, staticPatches.join("\n"));
        nestedPatchCallIds.add(callId);
        openNestedPatchCalls.push(callId);
        const turnId = payload.turn_id ?? payload.internal_chat_message_metadata_passthrough?.turn_id;
        if (typeof turnId === "string" && turnId.trim()) {
          const normalizedTurnId = turnId.trim();
          const turnCalls = nestedPatchCallsByTurn.get(normalizedTurnId) ?? [];
          turnCalls.push(callId);
          nestedPatchCallsByTurn.set(normalizedTurnId, turnCalls);
          nestedPatchTurnIds.set(callId, normalizedTurnId);
        }
      }
      let updatedCallId = null;
      if (callId && payload?.type === "patch_apply_end") {
        const turnId = typeof payload.turn_id === "string" ? payload.turn_id.trim() : "";
        const turnCallId = turnId ? nestedPatchCallsByTurn.get(turnId)?.at(-1) : null;
        const targetCallId = patchInputs.has(callId) ? callId : turnCallId ?? openNestedPatchCalls.at(-1) ?? callId;
        if (payload.success === false) {
          failedPatchCallIds.add(targetCallId);
        } else {
          const record = canonicalPatchChanges(payload.changes, projectPath);
          if (record) {
            const existing = records.get(targetCallId);
            records.set(targetCallId, {
              diff: existing ? `${existing.diff}\n${record.diff}` : record.diff,
              files: [...new Set([...(existing?.files ?? []), ...record.files])],
              status: payload.status ?? "completed",
              exitCode: 0,
            });
            updatedCallId = targetCallId;
          }
        }
      }
      if (callId && isToolResultPayload(payload) && patchInputs.has(callId) && patchResultFailed(payload)) {
        failedPatchCallIds.add(callId);
      }
      if (callId && isToolResultPayload(payload) && nestedPatchCallIds.has(callId)) {
        const index = openNestedPatchCalls.lastIndexOf(callId);
        if (index >= 0) openNestedPatchCalls.splice(index, 1);
        const turnId = nestedPatchTurnIds.get(callId);
        const turnCalls = turnId ? nestedPatchCallsByTurn.get(turnId) : null;
        const turnIndex = turnCalls?.lastIndexOf(callId) ?? -1;
        if (turnCalls && turnIndex >= 0) turnCalls.splice(turnIndex, 1);
        if (turnId && turnCalls?.length === 0) nestedPatchCallsByTurn.delete(turnId);
      }
      return updatedCallId;
    },
    finalize() {
      const finalizedIds = [];
      for (const [callId, patchInput] of patchInputs) {
        if (records.has(callId) || failedPatchCallIds.has(callId)) continue;
        const record = canonicalLegacyApplyPatch(patchInput, projectPath);
        if (record) {
          records.set(callId, { ...record, status: "completed", exitCode: 0 });
          finalizedIds.push(callId);
        }
      }
      return finalizedIds;
    },
  };
}

export function patchExecutionsFromRollout(text) {
  const tracker = createPatchExecutionTracker();
  const lines = Array.isArray(text) ? text : String(text ?? "").split(/\r?\n/);
  for (const line of lines) {
    if (!line.trim()) continue;
    let parsed;
    try {
      parsed = JSON.parse(line);
    } catch {
      continue;
    }
    tracker.onParsed(parsed);
  }
  tracker.finalize();
  return {
    projectPath: tracker.projectPath,
    records: tracker.records,
    nestedPatchCallIds: tracker.nestedPatchCallIds,
  };
}
