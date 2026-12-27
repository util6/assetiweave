/**
 * @file Shared pure predicates for Part semantic classification across cleaning passes.
 */
import { parseMetadata } from "./meta-and-diff.mjs";

export function cardTypeFromPart(part, metadata = parseMetadata(part?.metadata_json)) {
  const card = part?.content_card ?? metadata.content_card;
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
  const metadata = parseMetadata(part.metadata_json);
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
  const meta = parseMetadata(part.metadata_json);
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
  const meta = parseMetadata(part.metadata_json);
  if (
    meta.type === "protocol_frame" &&
    meta.plane === "harness" &&
    (String(part.text || "").includes("\n") || String(part.text || "").length > 240)
  ) {
    return false;
  }
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  return cardKind.endsWith(".ambient") || semanticRole === "ambient";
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
