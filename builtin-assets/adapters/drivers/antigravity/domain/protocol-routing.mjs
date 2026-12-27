/**
 * @file Antigravity wire-first protocol routing helpers for transcript parsing.
 * Pure driver-local logic (zero node:* imports, zero cleaning/ imports).
 * Full declarative profile classification & empty-turn pruning also run in shared cleaning/.
 */
import { compactObject, extractUserRequestText, metadata, parseJsonValue } from "../lib/helpers.mjs";

const BACKGROUND_NOTIFICATION_PATTERN = /^Background task completed\./i;
const TASK_NOTIFICATION_PATTERN = /<task-notification\b/i;
const TOOL_USE_ID_PATTERN = /<tool-use-id\b/i;
const SUBAGENT_NOTIFICATION_PATTERN = /<subagent_notification\b/i;

const ENVELOPE_TAGS = [
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
  "runtime_info",
  "ADDITIONAL_METADATA",
  "USER_SETTINGS_CHANGE",
  "environment_context",
  "system_information",
  "system-reminder",
  "CONTEXT_SUMMARY",
];

const SYSTEM_TAGS = [
  "system_message",
  "context_summary",
  "environment_context",
  "user_instructions",
  "task-notification",
  "subagent_notification",
  "system-reminder",
  "command-message",
  "local-command-stdout",
  "local-command-caveat",
];

const BARE_REQUEST_SHELLS = /^(?:<(?:user_request|user_query)[^>]*>\s*<\/(?:user_request|user_query)>\s*)+$/i;

function escapeTag(tag) {
  return tag.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function extractLeadingXmlTag(text) {
  const match = String(text ?? "").trim().match(/^<([A-Za-z][A-Za-z0-9_-]*)\b[^>]*>/);
  return match ? match[1] : null;
}

function stripEnvelopeBlocks(raw) {
  let remaining = String(raw ?? "");
  const envelopes = [];
  for (const tag of ENVELOPE_TAGS) {
    const re = new RegExp(`<${escapeTag(tag)}\\b[^>]*>[\\s\\S]*?<\\/${escapeTag(tag)}>`, "gi");
    remaining = remaining.replace(re, (match) => {
      envelopes.push(match.trim());
      return "\n";
    });
  }
  return { remaining, envelopes };
}

function unwrapRequestTag(raw) {
  let inner = String(raw ?? "").trim();
  const outer = inner.match(/^<USER_REQUEST\b[^>]*>([\s\S]*?)<\/USER_REQUEST>\s*$/i);
  if (outer) {
    inner = outer[1].trim();
  }
  const nested = inner.match(/<user_request\b[^>]*>([\s\S]*?)<\/user_request>/i);
  if (nested) {
    const before = inner.slice(0, nested.index).trim();
    const after = inner.slice(nested.index + nested[0].length).trim();
    return { prompt: nested[1].trim(), extraEnvelope: [before, after].filter(Boolean).join("\n\n") };
  }
  return { prompt: inner, extraEnvelope: "" };
}

function collapseBlankLines(text) {
  return String(text ?? "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

export function isAgentToolNotificationText(text) {
  const value = String(text ?? "").trim();
  if (!value) return false;
  if (BACKGROUND_NOTIFICATION_PATTERN.test(value)) return true;
  return TASK_NOTIFICATION_PATTERN.test(value) && TOOL_USE_ID_PATTERN.test(value);
}

export function isPromptEnvelopePart(part) {
  if (!part) return false;
  if (part.content_card?.kind === "prompt_envelope") return true;
  const meta = parseJsonValue(part.metadata_json) ?? {};
  return meta.prompt_envelope === true
    || meta.content_card?.kind === "prompt_envelope"
    || meta.content_card?.type === "prompt_envelope";
}

export function hasSubstantiveTurnOutput(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part) return false;
    const meta = parseJsonValue(part.metadata_json) ?? {};
    if (isPromptEnvelopePart(part)) return false;
    const kindStr = String(part.content_card?.kind ?? meta.content_card?.kind ?? "");
    const isUserSkill = (
      kindStr.endsWith(".skill")
      || meta.type === "skill"
      || part.content_card?.semantic_role === "skill"
    ) && (part.role === "user" || (part.role === "system" && part.kind === "metadata"));
    if (isUserSkill) return false;
    if (part.role === "user") return false;
    if (meta.type === "protocol_frame" || meta.content_card?.type === "protocol_frame") return false;
    if (part.role === "system" && part.kind === "metadata") return false;
    return true;
  });
}

export function turnHasAnswer(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part || part.role !== "assistant") return false;
    if (part.kind !== "text" && part.kind !== "code") return false;
    if (part.content_card?.semantic_role === "reasoning" || String(part.content_card?.kind ?? "").endsWith(".reasoning")) {
      return false;
    }
    return Boolean(String(part.text ?? "").trim());
  });
}

export function promptEnvelopePart(envelopeText) {
  const text = String(envelopeText ?? "").trim();
  if (!text || BARE_REQUEST_SHELLS.test(text)) return null;
  return {
    role: "system",
    kind: "metadata",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
    metadata_json: metadata(
      compactObject({ type: "prompt_envelope", format: "plain" }),
      { prompt_envelope: true, signal: "ambient" },
    ),
  };
}

export function buildProtocolAmbientPart({ tag = null, plane = "harness", text, metadata: extra = {} }) {
  const content = String(text ?? "").trim();
  if (!content) return null;
  const label = tag || "protocol_frame";
  return {
    role: "system",
    kind: "metadata",
    text: content,
    language: null,
    command: null,
    cwd: null,
    status: "completed",
    exit_code: null,
    source_execution_id: null,
    command_label: label,
    content_card: {
      schema_version: 1,
      kind: "antigravity.ambient",
      semantic_role: "ambient",
      renderer: "accordion",
    },
    metadata_json: metadata(
      compactObject({ type: "protocol_frame", format: "plain" }),
      {
        type: "protocol_frame",
        plane,
        tag: label,
        signal: "ambient",
        command_label: label,
        ...extra,
      },
    ),
  };
}

export function agentToolAmbientPart({ tag = null, text, metadata: extra = {} }) {
  return buildProtocolAmbientPart({
    tag: tag ?? "background-task-completed",
    plane: "agent_tool",
    text,
    metadata: { route: "process_card", ...extra },
  });
}

export function classifyPromptText(rawText, wire = {}, fsmState = "idle") {
  const raw = String(rawText ?? "").trim();
  if (!raw) {
    return {
      prompt: "",
      promptKind: null,
      promptTag: null,
      envelope: null,
      title: null,
      disposition: "Drop",
      plane: "harness",
      tag: null,
      dropped: true,
    };
  }

  if (wire?.isSystemByWire === true) {
    if (isAgentToolNotificationText(raw)) {
      return {
        prompt: raw,
        promptKind: "system",
        promptTag: "background-task-completed",
        envelope: null,
        title: "Background task completed",
        disposition: fsmState === "active_unanswered" ? "AbsorbIntoActiveTurn" : "OpenSystemTurn",
        plane: "agent_tool",
        tag: "background-task-completed",
        dropped: false,
      };
    }
    return {
      prompt: raw,
      promptKind: "system",
      promptTag: "system_message",
      envelope: null,
      title: "System message",
      disposition: fsmState === "active_unanswered" ? "AbsorbIntoActiveTurn" : "OpenSystemTurn",
      plane: "harness",
      tag: "system_message",
      dropped: false,
    };
  }

  if (isAgentToolNotificationText(raw)) {
    return {
      prompt: raw,
      promptKind: "system",
      promptTag: "background-task-completed",
      envelope: null,
      title: "Background task completed",
      disposition: fsmState === "active_unanswered" ? "AbsorbIntoActiveTurn" : "OpenSystemTurn",
      plane: "agent_tool",
      tag: "background-task-completed",
      dropped: false,
    };
  }

  if (SUBAGENT_NOTIFICATION_PATTERN.test(raw)) {
    return {
      prompt: raw,
      promptKind: "system",
      promptTag: "subagent_notification",
      envelope: null,
      title: "Subagent notification",
      disposition: fsmState === "active_unanswered" ? "AbsorbIntoActiveTurn" : "OpenSystemTurn",
      plane: "subagent",
      tag: "subagent_notification",
      dropped: false,
    };
  }

  // Strip known host XML envelopes outside/inside <USER_REQUEST>
  const { remaining: withoutOuterEnvelopes, envelopes } = stripEnvelopeBlocks(raw);
  const leadingTag = extractLeadingXmlTag(withoutOuterEnvelopes);
  if (leadingTag && SYSTEM_TAGS.includes(leadingTag.toLowerCase())) {
    const tagLower = leadingTag.toLowerCase();
    return {
      prompt: raw,
      promptKind: "system",
      promptTag: tagLower,
      envelope: null,
      title: tagLower,
      disposition: fsmState === "active_unanswered" ? "AbsorbIntoActiveTurn" : "OpenSystemTurn",
      plane: tagLower === "task-notification" ? "agent_tool" : (tagLower === "subagent_notification" ? "subagent" : "harness"),
      tag: tagLower,
      dropped: false,
    };
  }

  const unwrapped = unwrapRequestTag(withoutOuterEnvelopes);
  if (unwrapped.extraEnvelope) {
    envelopes.push(unwrapped.extraEnvelope);
  }
  const { remaining: cleanedPromptRaw, envelopes: innerEnvelopes } = stripEnvelopeBlocks(unwrapped.prompt);
  envelopes.push(...innerEnvelopes);

  let prompt = collapseBlankLines(cleanedPromptRaw);
  if (/^<USER_REQUEST\b/i.test(raw) && !extractUserRequestText(raw)) {
    return {
      prompt: "",
      promptKind: null,
      promptTag: null,
      envelope: null,
      title: null,
      disposition: "Drop",
      plane: "human",
      tag: null,
      dropped: true,
    };
  }
  if (!prompt && envelopes.length > 0) {
    prompt = raw;
    envelopes.length = 0;
  }

  const envelopeText = envelopes.filter((e) => e && !BARE_REQUEST_SHELLS.test(e)).join("\n\n").trim() || null;
  const isBracketMarker = /^\[Request interrupted by user[^\]]*\]$/i.test(prompt);
  if (isBracketMarker) {
    return {
      prompt,
      promptKind: "system",
      promptTag: "bracket_marker",
      envelope: envelopeText,
      title: prompt,
      disposition: "OpenSystemTurn",
      plane: "harness",
      tag: "bracket_marker",
      dropped: false,
    };
  }

  const postTag = extractLeadingXmlTag(prompt);
  if (postTag && SYSTEM_TAGS.includes(postTag.toLowerCase())) {
    const tagLower = postTag.toLowerCase();
    return {
      prompt,
      promptKind: "system",
      promptTag: tagLower,
      envelope: envelopeText,
      title: tagLower,
      disposition: "OpenSystemTurn",
      plane: tagLower === "task-notification" ? "agent_tool" : "harness",
      tag: tagLower,
      dropped: false,
    };
  }

  return {
    prompt: prompt || raw,
    promptKind: null,
    promptTag: null,
    envelope: envelopeText,
    title: null,
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    tag: null,
    dropped: false,
  };
}
