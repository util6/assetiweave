/**
 * @file Shared pure predicates for Part semantic classification across cleaning passes.
 */
import { parseMetadata } from "./meta-and-diff.mjs";

export function cardTypeFromPart(part, metadata) {
  const directCard = part?.content_card;
  const card = directCard ?? (metadata ?? parseMetadata(part?.metadata_json)).content_card;
  if (typeof card?.type === "string") return card.type;
  const kind = card?.kind;
  if (typeof kind === "string" && kind.includes(".")) {
    return kind.split(".").slice(1).join(".");
  }
  return null;
}

export function isPromptEnvelopePart(part) {
  if (!part) return false;
  if (part.content_card?.kind === "prompt_envelope") return true;
  const rawMeta = part.metadata_json;
  if (typeof rawMeta === "string") {
    if (!rawMeta.includes("prompt_envelope")) return false;
  } else if (!rawMeta || typeof rawMeta !== "object") {
    return false;
  }
  const metadata = parseMetadata(rawMeta);
  return (
    metadata.prompt_envelope === true ||
    metadata.content_card?.kind === "prompt_envelope" ||
    metadata.content_card?.type === "prompt_envelope"
  );
}

export function isSkillPart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.kind === "skill") return true;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  if (
    cardKind.endsWith(".skill") ||
    semanticRole === "skill" ||
    semanticRole === "skill-content"
  ) {
    return true;
  }
  const rawMeta = part.metadata_json;
  if (typeof rawMeta === "string") {
    if (!rawMeta.includes('"skill"')) return false;
  } else if (!rawMeta || typeof rawMeta !== "object") {
    return false;
  }
  const meta = parseMetadata(rawMeta);
  return meta.type === "skill";
}

export function isFileChangePart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.kind === "diff") return true;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  return cardKind.endsWith(".file_change") || cardKind.endsWith(".file-change") || semanticRole === "file-change";
}

export function isAmbientPart(part) {
  if (!part || typeof part !== "object") return false;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const renderer = String(part.content_card?.renderer || "").toLowerCase();
  if (cardKind === "prompt_envelope" || renderer === "accordion") return false;
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  if (!cardKind.endsWith(".ambient") && semanticRole !== "ambient") return false;
  const rawMeta = part.metadata_json;
  if (typeof rawMeta === "string") {
    if (!rawMeta.includes("protocol_frame")) return true;
  } else if (!rawMeta || typeof rawMeta !== "object") {
    return true;
  }
  const meta = parseMetadata(rawMeta);
  if (
    meta.type === "protocol_frame" &&
    meta.plane === "harness" &&
    (String(part.text || "").includes("\n") || String(part.text || "").length > 240)
  ) {
    return false;
  }
  return true;
}

function isUserSideSkillPart(part, metadata) {
  const type = cardTypeFromPart(part, metadata);
  const cardKind = part.content_card?.kind ?? metadata.content_card?.kind ?? "";
  const isSkill =
    type === "skill" ||
    metadata.type === "skill" ||
    cardKind.endsWith(".skill") ||
    part.semantic_role === "skill" ||
    part.content_card?.semantic_role === "skill";
  if (!isSkill) return false;
  return part.role === "user" || (part.role === "system" && part.kind === "metadata");
}

function isAbsorbedProtocolPart(part, metadata) {
  return (
    metadata.type === "protocol_frame" ||
    metadata.content_card?.type === "protocol_frame"
  );
}

export function hasSubstantiveTurnOutput(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part) return false;
    const metadata = parseMetadata(part.metadata_json);
    if (isPromptEnvelopePart(part)) return false;
    if (isUserSideSkillPart(part, metadata)) return false;
    if (part.role === "user") return false;
    if (isAbsorbedProtocolPart(part, metadata)) return false;
    if (part.role === "system" && part.kind === "metadata") return false;
    return true;
  });
}

const isPlainObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);
const hasNonEmptyString = (value) => typeof value === "string" && value.trim().length > 0;
const normalizeSemanticKey = (value) => String(value ?? "").trim().toLowerCase().replace(/[\s_-]+/g, "_");

function parsePurpose(value) {
  if (isPlainObject(value)) return value;
  if (typeof value !== "string" || !value.trim()) return null;
  try {
    const parsed = JSON.parse(value);
    return isPlainObject(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

export function isChildSession(session) {
  if (!session || typeof session !== "object") return false;
  if (session.execution_origin === "subagent" || session.user_visible === false) return true;
  if (session.is_subagent === true || session.isSubagent === true) return true;
  if (hasNonEmptyString(session.parent_session_id) || hasNonEmptyString(session.parent_external_id)) return true;
  const purpose = parsePurpose(session.execution_purpose);
  if (!purpose) return false;
  const kind = String(purpose.kind ?? purpose.type ?? "").toLowerCase();
  return kind === "delegate_task" || kind === "subagent";
}

function contentCardOf(part, metadata) {
  const direct = part?.content_card;
  if (isPlainObject(direct)) return direct;
  const resolvedMeta = metadata ?? parseMetadata(part?.metadata_json);
  const card = resolvedMeta?.content_card ?? resolvedMeta?.contentCard;
  return isPlainObject(card) ? card : null;
}

function cardKindOf(part, metadata) {
  const card = contentCardOf(part, metadata);
  if (!card) return null;
  if (hasNonEmptyString(card.kind)) return card.kind.trim();
  return hasNonEmptyString(card.type) ? card.type.trim() : null;
}

function cardLeafKey(kind) {
  if (typeof kind !== "string") return "";
  const dot = kind.lastIndexOf(".");
  const leaf = dot >= 0 ? kind.slice(dot + 1) : kind;
  return leaf.trim().toLowerCase().replace(/[-_]+/g, "");
}

function semanticRoleKey(part, metadata) {
  const card = contentCardOf(part, metadata);
  return normalizeSemanticKey(card?.semantic_role ?? card?.semanticRole ?? part?.semantic_role);
}

function isUserPart(part, metadata) {
  if (!part || typeof part !== "object") return false;
  if (String(part.role ?? "").toLowerCase() === "user") return true;
  return cardLeafKey(cardKindOf(part, metadata)) === "user";
}

function isCommandPart(part, metadata) {
  if (!part || typeof part !== "object") return false;
  if (String(part.kind ?? "").toLowerCase() === "command") return true;
  if (semanticRoleKey(part, metadata) === "command") return true;
  if (cardLeafKey(cardKindOf(part, metadata)) === "command") return true;
  return part.command != null && String(part.command).trim() !== "";
}

function isResultPart(part, metadata) {
  if (!part || typeof part !== "object") return false;
  if (semanticRoleKey(part, metadata) === "result") return true;
  const cardKind = cardKindOf(part, metadata);
  if (cardKind) {
    const lowerCard = cardKind.toLowerCase();
    if (lowerCard === "result" || lowerCard.endsWith(".result")) return true;
    if (lowerCard.includes(".") || lowerCard === "file_change" || lowerCard === "file-change") return false;
  }
  const kind = String(part.kind ?? "").toLowerCase();
  if (kind === "result") return true;
  if (kind === "file_change") return false;
  const resolvedMeta = metadata ?? parseMetadata(part?.metadata_json);
  const metadataType = String(resolvedMeta?.type ?? "").toUpperCase();
  if (metadataType === "RESULT" || metadataType === "RUN_COMMAND" || metadataType === "TOOL_RESULT") return true;
  return String(part.role ?? "").toLowerCase() === "tool"
    && (part.command == null || String(part.command).trim() === "")
    && hasNonEmptyString(part.source_execution_id);
}

function hasPartText(part) {
  return Boolean(part) && typeof part === "object"
    && (hasNonEmptyString(part.text) || hasNonEmptyString(part.command));
}

function isAnswerCandidate(part, metadata) {
  if (!part || typeof part !== "object") return false;
  if (isUserPart(part, metadata) || isCommandPart(part, metadata) || isResultPart(part, metadata)) return false;
  const cardKind = cardKindOf(part, metadata);
  if (cardKind) {
    const lowerCard = cardKind.toLowerCase();
    return lowerCard === "answer" || lowerCard.endsWith(".answer");
  }
  if (String(part.role ?? "").toLowerCase() !== "assistant") return false;
  const kind = String(part.kind ?? "").toLowerCase();
  if (!["", "text", "code", "code_block", "codeblock", "markdown"].includes(kind)) return false;
  const text = String(part.text ?? "").trim();
  return !text.startsWith('{"queries":') && !text.startsWith('{"query":');
}

export function turnHasAnswer(turn) {
  if (!turn || typeof turn !== "object") return false;
  if (hasNonEmptyString(turn.response)) return true;
  const parts = Array.isArray(turn.parts) ? turn.parts : [];
  const entries = [];
  let lastToolIndex = -1;
  for (let index = 0; index < parts.length; index += 1) {
    const part = parts[index];
    if (!part || typeof part !== "object") continue;
    const metadata = parseMetadata(part.metadata_json);
    if (isUserPart(part, metadata)) continue;
    if (isCommandPart(part, metadata) || isResultPart(part, metadata)) lastToolIndex = index;
    entries.push({ index, part, metadata });
  }
  for (let cursor = entries.length - 1; cursor >= 0; cursor -= 1) {
    const { part, metadata } = entries[cursor];
    if (metadata?.is_final_answer === true && hasPartText(part)) return true;
  }
  for (let cursor = entries.length - 1; cursor >= 0; cursor -= 1) {
    const { index, part, metadata } = entries[cursor];
    if (!isAnswerCandidate(part, metadata)) continue;
    if (lastToolIndex >= 0 && index <= lastToolIndex) break;
    if (hasPartText(part)) return true;
  }
  return false;
}
