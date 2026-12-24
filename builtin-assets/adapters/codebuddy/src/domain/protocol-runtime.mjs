/**
 * @file CodeBuddy 声明式协议帧运行时：Wire-First 分类、属性标题派生与空轮实质输出判定。
 * Profile 严格通过 `loadProtocolProfile(new URL(...))` 读取，禁止任何模块解析器。
 */
import {
  buildPromptEnvelopePart,
  classifyFrame,
  loadProtocolProfile,
} from "../../protocol-frames/index.mjs";

export const PROTOCOL_PROFILE = loadProtocolProfile(new URL("./protocol-profile.json", import.meta.url));

function collapse(text) {
  return String(text ?? "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

const BARE_REQUEST_SHELLS = /^(?:<(?:user_request|user_query)[^>]*>\s*<\/(?:user_request|user_query)>\s*)+$/i;

function stripBareRequestShells(envelope) {
  if (typeof envelope !== "string") return envelope ?? null;
  return BARE_REQUEST_SHELLS.test(envelope.trim()) ? null : envelope;
}

function truncateTitle(text, fallback) {
  const cleaned = String(text ?? "").replace(/\s+/g, " ").trim();
  if (!cleaned) return fallback;
  return cleaned.length <= 80 ? cleaned : `${cleaned.slice(0, 77).trim()}...`;
}

function readOpenTagAttribute(raw, attribute) {
  const match = String(raw ?? "").match(new RegExp(`\\b${attribute}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").replace(/\s+/g, " ").trim();
}

function teammateMessageTitle(raw, attrs, fallback) {
  const summary = String(attrs?.summary ?? readOpenTagAttribute(raw, "summary") ?? "").trim();
  const teammateId = String(attrs?.teammate_id ?? readOpenTagAttribute(raw, "teammate_id") ?? "").trim();
  if (summary) {
    const combined = teammateId && teammateId !== "system" ? `${teammateId}: ${summary}` : summary;
    return truncateTitle(combined, fallback);
  }
  return fallback;
}

function emptyClassification(rawText) {
  return {
    prompt: typeof rawText === "string" ? rawText : "",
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
}

export function classifyPromptText(rawText, wire = {}) {
  const raw = typeof rawText === "string" ? rawText : "";
  if (!raw.trim()) {
    if (wire && (wire.skipRun === true || wire.ignored === true)) {
      return { ...emptyClassification(rawText), dropped: true, disposition: "Drop", plane: "harness", source: "wire" };
    }
    return emptyClassification(rawText);
  }
  const event = { ...(wire && typeof wire === "object" ? wire : {}), text: raw };
  const result = classifyFrame(event, "idle", PROTOCOL_PROFILE);
  const base = {
    disposition: result.disposition,
    plane: result.plane,
    source: result.source,
    tag: result.tag ?? null,
    attrs: result.attrs ?? {},
    dropped: false,
  };
  if (result.disposition === "Drop") {
    return {
      ...base,
      dropped: true,
      prompt: "",
      promptKind: null,
      promptTag: null,
      envelope: null,
      title: null,
    };
  }
  if (result.disposition === "StripAndOpenHumanTurn") {
    const prompt = result.source === "profile" ? collapse(result.prompt) : raw.trim();
    if (!prompt && result.envelope && result.source === "profile") {
      return {
        ...base,
        prompt: raw.trim(),
        promptKind: null,
        promptTag: null,
        envelope: null,
        title: null,
      };
    }
    return {
      ...base,
      prompt,
      promptKind: null,
      promptTag: null,
      envelope: stripBareRequestShells(result.envelope),
      title: null,
    };
  }
  const tag = result.tag ?? null;
  const title = tag === "teammate-message"
    ? teammateMessageTitle(raw, result.attrs, result.title ?? null)
    : (result.title ?? null);
  return {
    ...base,
    prompt: raw.trim(),
    promptKind: "system",
    promptTag: tag,
    envelope: result.envelope ?? null,
    title,
  };
}

export function promptEnvelopePart(text) {
  return buildPromptEnvelopePart(text);
}

function parseMetadata(value) {
  if (!value) return {};
  if (typeof value === "object") return value;
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function cardType(part, metadata) {
  const card = part.content_card ?? metadata.content_card;
  if (typeof card?.type === "string") return card.type;
  const kind = card?.kind;
  if (typeof kind === "string" && kind.includes(".")) return kind.split(".").slice(1).join(".");
  return null;
}

export function isPromptEnvelopePart(part) {
  if (!part) return false;
  if (part.content_card?.kind === "prompt_envelope") return true;
  const metadata = parseMetadata(part.metadata_json);
  return metadata.prompt_envelope === true
    || metadata.content_card?.kind === "prompt_envelope"
    || metadata.content_card?.type === "prompt_envelope";
}

function isUserSideSkillPart(part, metadata) {
  const type = cardType(part, metadata);
  const cardKind = part.content_card?.kind ?? metadata.content_card?.kind ?? "";
  const isSkill = type === "skill"
    || metadata.type === "skill"
    || cardKind.endsWith(".skill")
    || part.semantic_role === "skill"
    || part.content_card?.semantic_role === "skill";
  if (!isSkill) return false;
  return part.role === "user" || (part.role === "system" && part.kind === "metadata");
}

function isAbsorbedProtocolPart(part, metadata) {
  return metadata.type === "protocol_frame" || metadata.content_card?.type === "protocol_frame";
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
