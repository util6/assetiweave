/**
 * @file Codex-local declarative protocol frame classifier & Card Contract v1 part builders.
 * Zero `node:*` imports, zero imports from `cleaning/`.
 */
import profile from "../protocol-profile.json" with { type: "json" };
import { compactObject, parseJsonValue } from "./json-text.mjs";

const ENVELOPE_TAGS = new Set((profile.envelopeTags || []).map((t) => t.toLowerCase()));
const SYSTEM_TAGS = new Set((profile.systemTags || []).map((t) => t.toLowerCase()));
const REQUEST_TAGS = new Set((profile.requestTags || []).map((t) => t.toLowerCase()));
const MD_SECTION_HEADERS = (profile.markdownSectionHeaders || []).map((h) => h.trim()).filter(Boolean);
const TAG_DISPOSITIONS = Object.fromEntries(
  Object.entries(profile.tagDispositions || {}).map(([k, v]) => [k.toLowerCase(), v]),
);
const ACCORDION_HARNESS_TAGS = new Set([
  "cb_summary",
  "context_summary",
  "conversation_history_summary",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
]);
const COMPACT_PROTOCOL_MAX_CHARS = 240;
const BARE_REQUEST_SHELLS = /^(?:<(?:user_request|user_query)[^>]*>\s*<\/(?:user_request|user_query)>\s*)+$/i;

function collapse(text) {
  return String(text ?? "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function parseTagAttrs(rawAttrText) {
  const attrs = {};
  const re = /([a-zA-Z_][\w-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
  let match;
  while ((match = re.exec(rawAttrText || ""))) {
    attrs[match[1]] = match[2] ?? match[3] ?? "";
  }
  return attrs;
}

function extractXmlBlocks(raw, tagSet) {
  const kept = [];
  const extracted = [];
  const lowerRaw = raw.toLowerCase();
  let cursor = 0;
  const openRe = /<([a-zA-Z][\w-]*)(\s[^>]*)?>/g;
  while (cursor < raw.length) {
    openRe.lastIndex = cursor;
    const match = openRe.exec(raw);
    if (!match) {
      kept.push(raw.slice(cursor));
      break;
    }
    const tag = match[1].toLowerCase();
    const attrsText = match[2] || "";
    if (!tagSet.has(tag)) {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
      continue;
    }
    if (/\/\s*>$/.test(match[0])) {
      kept.push(raw.slice(cursor, match.index));
      extracted.push({ tag, attrs: parseTagAttrs(attrsText), raw: match[0], inner: "" });
      cursor = openRe.lastIndex;
      continue;
    }
    const closeToken = `</${tag}>`;
    const closeIdx = lowerRaw.indexOf(closeToken, openRe.lastIndex);
    if (closeIdx < 0) {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
      continue;
    }
    const endIdx = closeIdx + closeToken.length;
    kept.push(raw.slice(cursor, match.index));
    extracted.push({
      tag,
      attrs: parseTagAttrs(attrsText),
      raw: raw.slice(match.index, endIdx),
      inner: raw.slice(openRe.lastIndex, closeIdx).trim(),
    });
    cursor = endIdx;
  }
  return { remainder: collapse(kept.join("\n")), extracted };
}

function stripMarkdownSections(text) {
  if (!MD_SECTION_HEADERS.length || !text) return { remainder: text, sections: [] };
  const escaped = MD_SECTION_HEADERS.map((h) => h.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const headerRe = new RegExp(`^#\\s+(?:${escaped.join("|")})\\b[^\\n]*$`, "i");
  const lines = text.split(/\r?\n/);
  const kept = [];
  const sections = [];
  let inSection = false;
  let current = [];
  const flush = () => {
    if (current.length) sections.push(current.join("\n").trim());
    current = [];
  };
  for (const line of lines) {
    if (headerRe.test(line.trim())) {
      if (inSection) flush();
      inSection = true;
      current.push(line);
      continue;
    }
    if (inSection) {
      if (/^#\s+/.test(line.trim()) && !headerRe.test(line.trim())) {
        flush();
        inSection = false;
        kept.push(line);
      } else {
        current.push(line);
      }
      continue;
    }
    kept.push(line);
  }
  if (inSection) flush();
  return { remainder: collapse(kept.join("\n")), sections };
}

function unwrapRequestTags(text) {
  let current = String(text ?? "");
  let matched = false;
  for (let depth = 0; depth < 4; depth += 1) {
    const res = extractXmlBlocks(current, REQUEST_TAGS);
    if (!res.extracted.length) break;
    matched = true;
    const inner = res.extracted.map((b) => b.inner).filter(Boolean).join("\n\n");
    const combined = [inner, res.remainder].filter(Boolean).join("\n\n").trim();
    current = combined;
  }
  return { text: current, matched };
}

function matchWireRule(wire) {
  for (const rule of profile.wireRules || []) {
    const entries = Object.entries(rule.match || {});
    if (!entries.length) continue;
    const ok = entries.every(([k, expected]) => wire?.[k] === expected);
    if (ok) return rule;
  }
  return null;
}

function dispositionFor(rule, fsmState) {
  if (!rule) return null;
  if (fsmState === "idle") return rule.whenIdle ?? null;
  if (fsmState === "active_unanswered") return rule.whenUnanswered ?? null;
  return rule.whenAnswered ?? null;
}

function stripBareRequestShells(envelope) {
  if (typeof envelope !== "string") return envelope ?? null;
  return BARE_REQUEST_SHELLS.test(envelope.trim()) ? null : envelope;
}

export function classifyPromptText(rawText, wire = {}, fsmState = "idle") {
  const source = String(rawText ?? "");
  const trimmed = source.trim();
  const base = {
    prompt: source,
    promptKind: null,
    promptTag: null,
    envelope: null,
    title: null,
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    source: "text",
    tag: null,
    attrs: {},
    dropped: false,
  };
  if (!trimmed) return base;

  const wireRule = matchWireRule(wire || {});
  if (wireRule && wireRule.plane !== "human") {
    const disp = dispositionFor(wireRule, fsmState) || "AttachToSession";
    return {
      ...base,
      plane: wireRule.plane,
      source: "wire",
      disposition: disp,
      dropped: disp === "Drop",
      promptKind: "system",
      promptTag: wire?.developerRole ? "developer" : "provenance-frame",
      tag: wire?.developerRole ? "developer" : "provenance-frame",
    };
  }

  const allKnown = new Set([...ENVELOPE_TAGS, ...SYSTEM_TAGS, ...Object.keys(TAG_DISPOSITIONS)]);
  const strippedTags = extractXmlBlocks(source, allKnown);
  const mdStripped = stripMarkdownSections(strippedTags.remainder);
  const unwrapped = unwrapRequestTags(mdStripped.remainder);

  // Explicit single tag disposition (e.g., subagent_notification, turn_aborted, local-command-*)
  const primaryBlock = strippedTags.extracted.find((b) => TAG_DISPOSITIONS[b.tag])
    || strippedTags.extracted.find((b) => SYSTEM_TAGS.has(b.tag))
    || strippedTags.extracted[0]
    || null;

  const envelopeParts = [
    ...strippedTags.extracted.filter((b) => ENVELOPE_TAGS.has(b.tag) && !TAG_DISPOSITIONS[b.tag]).map((b) => b.raw),
    ...mdStripped.sections,
  ];
  const envelopeText = stripBareRequestShells(collapse(envelopeParts.join("\n\n")) || null);

  if (wireRule && wireRule.plane === "human") {
    const prompt = collapse(unwrapped.text) || trimmed;
    return {
      ...base,
      prompt,
      envelope: envelopeText,
      plane: "human",
      disposition: "StripAndOpenHumanTurn",
    };
  }

  if (primaryBlock && !unwrapped.text) {
    const dispRule = TAG_DISPOSITIONS[primaryBlock.tag];
    if (dispRule) {
      const disp = dispositionFor(dispRule, fsmState) || "OpenSystemTurn";
      return {
        ...base,
        prompt: primaryBlock.inner || primaryBlock.raw,
        envelope: null,
        plane: dispRule.plane || "harness",
        tag: primaryBlock.tag,
        attrs: primaryBlock.attrs || {},
        promptKind: "system",
        promptTag: primaryBlock.tag,
        disposition: disp,
        dropped: disp === "Drop",
      };
    }
    if (SYSTEM_TAGS.has(primaryBlock.tag) || ENVELOPE_TAGS.has(primaryBlock.tag)) {
      return {
        ...base,
        prompt: primaryBlock.inner || primaryBlock.raw,
        envelope: envelopeText,
        plane: "harness",
        tag: primaryBlock.tag,
        attrs: primaryBlock.attrs || {},
        promptKind: "system",
        promptTag: primaryBlock.tag,
        disposition: "OpenSystemTurn",
        dropped: false,
      };
    }
  }

  // Human prompt accompanied by stripped envelopes or AGENTS.md headers
  const hasRemainder = Boolean(unwrapped.text.trim());
  if (!hasRemainder && envelopeText) {
    return {
      ...base,
      prompt: envelopeText,
      envelope: envelopeText,
      plane: "harness",
      tag: primaryBlock?.tag ?? "environment_context",
      promptKind: "system",
      promptTag: primaryBlock?.tag ?? "environment_context",
      disposition: "OpenSystemTurn",
    };
  }

  return {
    ...base,
    prompt: collapse(unwrapped.text) || trimmed,
    envelope: envelopeText,
    tag: primaryBlock?.tag ?? null,
    attrs: primaryBlock?.attrs ?? {},
  };
}

export function promptEnvelopePart(text) {
  if (!text || !String(text).trim()) return null;
  return {
    role: "system",
    kind: "metadata",
    text: String(text).trim(),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  };
}

export function buildAbsorbedProtocolPart(input = {}) {
  const adapterPrefix = typeof input.adapterPrefix === "string" && input.adapterPrefix.trim()
    ? input.adapterPrefix.trim()
    : "codex";
  const tag = typeof input.tag === "string" && input.tag.trim() ? input.tag.trim() : "protocol";
  const plane = typeof input.plane === "string" && input.plane.trim() ? input.plane.trim() : "harness";
  const text = input.text === undefined || input.text === null ? "" : String(input.text).trim();
  const loweredTag = tag.toLowerCase();
  const useAccordion = plane === "harness" && (
    ACCORDION_HARNESS_TAGS.has(loweredTag)
    || text.length > COMPACT_PROTOCOL_MAX_CHARS
    || text.includes("\n")
  );
  const commandLabel = useAccordion
    ? (ACCORDION_HARNESS_TAGS.has(loweredTag)
      ? (loweredTag.includes("summary") ? "上下文摘要" : "宿主上下文")
      : tag)
    : null;
  const meta = compactObject({
    ...(input.metadata && typeof input.metadata === "object" ? input.metadata : {}),
    type: "protocol_frame",
    tag,
    plane,
  });
  return {
    role: "system",
    kind: "metadata",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: commandLabel,
    metadata_json: JSON.stringify(meta),
    content_card: {
      schema_version: 1,
      kind: `${adapterPrefix}.ambient`,
      semantic_role: "ambient",
      renderer: useAccordion ? "accordion" : "compact_action",
    },
  };
}

export function isPromptEnvelopePart(part) {
  if (!part) return false;
  if (part.content_card?.kind === "prompt_envelope") return true;
  const meta = parseJsonValue(part.metadata_json) || {};
  return meta.prompt_envelope === true
    || meta.content_card?.kind === "prompt_envelope"
    || meta.content_card?.type === "prompt_envelope";
}

function isAbsorbedProtocolPart(part, meta) {
  return meta?.type === "protocol_frame" || meta?.content_card?.type === "protocol_frame";
}

export function hasSubstantiveTurnOutput(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part) return false;
    const meta = parseJsonValue(part.metadata_json) || {};
    if (isPromptEnvelopePart(part)) return false;
    if (part.role === "user") return false;
    if (isAbsorbedProtocolPart(part, meta)) return false;
    if (part.role === "system" && part.kind === "metadata") return false;
    return true;
  });
}

export function turnHasAnswer(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  let lastToolIndex = -1;
  for (let i = 0; i < turn.parts.length; i += 1) {
    const part = turn.parts[i];
    if (!part) continue;
    const kind = String(part.content_card?.kind ?? "").toLowerCase();
    if (part.kind === "command" || kind.endsWith(".command") || kind.endsWith(".result") || part.role === "tool") {
      lastToolIndex = i;
    }
  }
  for (let i = turn.parts.length - 1; i >= 0; i -= 1) {
    const part = turn.parts[i];
    if (!part || part.role !== "assistant") continue;
    if (lastToolIndex >= 0 && i <= lastToolIndex) break;
    const kind = String(part.content_card?.kind ?? "").toLowerCase();
    if (kind.endsWith(".answer") || (part.kind === "text" && !kind)) {
      if (typeof part.text === "string" && part.text.trim()) return true;
    }
  }
  return false;
}

export function displayTurns(turns) {
  return turns
    .filter((turn) => hasSubstantiveTurnOutput(turn)
      || (turn?.prompt_kind !== "system" && Boolean(String(turn?.user_text ?? turn?.prompt ?? "").trim())))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}
