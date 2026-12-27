import {
  applyTextBudgets,
  captureRawCommands,
  compactAmbientActions,
  mergeInterruptedTurns,
  normalizeSessionPayload,
} from "../../payload-policy.mjs";
import { pruneEmptyTurns } from "../../protocol-frames/index.mjs";
import { ADAPTER_ID } from "../lib/protocol.mjs";

export function buildUserTurn({ entry, prompt, turnIndex, promptKind = null, promptTag = null, title = null, envelope = null }) {
  return {
    external_id: entry.id || `turn-${turnIndex}`,
    turn_index: turnIndex,
    user_text: prompt,
    title,
    started_at: entry.timestamp ? new Date(entry.timestamp).toISOString() : null,
    ended_at: null,
    model: null,
    parts: [
      ...(envelope ? [envelope] : []),
      {
        role: "user",
        kind: "text",
        text: prompt,
        language: null,
        command: null,
        cwd: entry.cwd || null,
        status: null,
        exit_code: null,
        source_execution_id: null,
        metadata_json: null,
      },
    ],
    ...(promptKind ? { prompt_kind: promptKind, prompt_tag: promptTag } : {}),
  };
}

export function buildReasoningPart({ text, cwd, sourceType = "reasoning" }) {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: cwd || null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: JSON.stringify({ source_type: sourceType }),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.reasoning`,
      semantic_role: "reasoning",
      renderer: "markdown",
    },
  };
}

export function buildAnswerPart({ text, cwd }) {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: cwd || null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.answer`,
      semantic_role: "answer",
      renderer: "markdown",
    },
  };
}

export function extractAssistantMessageParts(entry) {
  const items = Array.isArray(entry.content)
    ? entry.content
    : (typeof entry.content === "string" && entry.content.trim()
        ? [{ type: "output_text", text: entry.content }]
        : (typeof entry.text === "string" && entry.text.trim()
            ? [{ type: "output_text", text: entry.text }]
            : []));

  const parts = [];
  for (const c of items) {
    if (!c) continue;
    if (typeof c === "string") {
      if (c.trim()) {
        parts.push(buildAnswerPart({ text: c.trim(), cwd: entry.cwd }));
      }
      continue;
    }

    if (c.type === "reasoning" || c.type === "thinking") {
      const reasoningText = c.text || c.thinking || "";
      if (reasoningText.trim()) {
        parts.push(buildReasoningPart({ text: reasoningText.trim(), cwd: entry.cwd, sourceType: c.type }));
      }
    } else if (c.type === "text" || c.type === "output_text" || !c.type) {
      const answerText = typeof c.text === "string" ? c.text : (typeof c.content === "string" ? c.content : "");
      if (answerText.trim()) {
        parts.push(buildAnswerPart({ text: answerText, cwd: entry.cwd }));
      }
    }
  }
  return parts;
}

export function finalizeSessionPayload(session) {
  mergeInterruptedTurns(session, { adapterPrefix: "codebuddy" });
  pruneEmptyTurns(session);
  const rawCommands = captureRawCommands(session);
  const normalized = normalizeSessionPayload(session);
  return applyTextBudgets(compactAmbientActions(normalized, { adapterPrefix: "codebuddy", rawCommands }));
}
