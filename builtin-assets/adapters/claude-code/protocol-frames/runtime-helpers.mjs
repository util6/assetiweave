/**
 * @file 内置对话适配器共享协议帧运行时工厂与空轮裁剪守卫。
 */
import { classifyFrame } from "./frame-classifier.mjs";
import { buildPromptEnvelopePart } from "./turn-fsm.mjs";

const BARE_REQUEST_SHELLS = /^(?:<(?:user_request|user_query)[^>]*>\s*<\/(?:user_request|user_query)>\s*)+$/i;

function collapse(text) {
  return String(text ?? "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function stripBareRequestShells(envelope) {
  if (typeof envelope !== "string") return envelope ?? null;
  return BARE_REQUEST_SHELLS.test(envelope.trim()) ? null : envelope;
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

/**
 * 判定零件是否为剥离出的宿主上下文折叠卡片（`prompt_envelope`）。
 * @param {object|null|undefined} part
 * @returns {boolean}
 */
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

/**
 * 空轮守卫：仅当轮次包含助手文本/思考/命令/工具/结果/文件变更/子代理锚点等实质输出时返回 true。
 * `prompt_envelope`、用户侧 `skill`、用户提问文本与吸收的协议过程帧均不计为实质输出。
 * @param {object|null|undefined} turn
 * @returns {boolean}
 */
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

/**
 * 在跨轮续接合并之后执行空轮裁剪：
 * - 子会话不裁剪；
 * - 所有无实质输出的 system 轮与非末尾空人类轮被清理；
 * - 末尾带非空人类提问的轮次默认保留，并连续重排 `turn_index`。
 * @param {object} session
 * @param {{keepTrailingHuman?: boolean}} [options]
 * @returns {object}
 */
export function pruneEmptyTurns(session, { keepTrailingHuman = true } = {}) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) return session;
  if (session.user_visible === false || session.execution_origin === "subagent") return session;
  const lastIndex = session.turns.length - 1;
  const kept = session.turns.filter((turn, index) => {
    if (hasSubstantiveTurnOutput(turn)) return true;
    const promptText = String(turn?.user_text ?? turn?.prompt ?? "").trim();
    return Boolean(keepTrailingHuman && index === lastIndex && turn?.prompt_kind !== "system" && promptText);
  });
  kept.forEach((turn, index) => {
    if (turn && typeof turn === "object") turn.turn_index = index;
  });
  session.turns = kept;
  return session;
}

/**
 * 为某个适配器构建基于声明式 profile 的协议帧运行时助手。
 * @param {object} profile
 * @param {{handleEmpty?: (rawText: string, wire: object) => object|null, deriveTitle?: (raw: string, result: object) => string|null}} [options]
 */
export function createProtocolRuntime(profile, options = {}) {
  const handleEmpty = typeof options.handleEmpty === "function" ? options.handleEmpty : null;
  const deriveTitle = typeof options.deriveTitle === "function" ? options.deriveTitle : null;

  function classifyPromptText(rawText, wire = {}, fsmState = "idle") {
    const raw = typeof rawText === "string" ? rawText : "";
    const safeWire = wire && typeof wire === "object" ? wire : {};
    if (!raw.trim()) {
      const handled = handleEmpty ? handleEmpty(rawText, safeWire, emptyClassification(rawText)) : null;
      return handled ?? emptyClassification(rawText);
    }
    const event = { ...safeWire, text: raw };
    const result = classifyFrame(event, fsmState, profile);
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
    const title = deriveTitle ? deriveTitle(raw, result) : (result.title ?? null);
    return {
      ...base,
      prompt: raw.trim(),
      promptKind: "system",
      promptTag: tag,
      envelope: result.envelope ?? null,
      title,
    };
  }

  return {
    PROTOCOL_PROFILE: profile,
    classifyPromptText,
    promptEnvelopePart: buildPromptEnvelopePart,
    isPromptEnvelopePart,
    hasSubstantiveTurnOutput,
    pruneEmptyTurns,
  };
}
