import { metadata } from "./protocol.mjs";
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

export {
  MAX_COMPACTED_TOOL_TEXT_CHARS,
  MAX_ENVELOPE_PART_CHARS,
  MAX_HIGH_VALUE_PART_CHARS,
  MAX_PART_TEXT_CHARS,
  MAX_SECONDARY_PART_CHARS,
  MAX_STANDARD_PART_CHARS,
  applyTextBudgets,
  budgetTier,
  compactLowSignalToolOutput,
  compactToolTextForBrowsing,
  isHighPriorityBrowsePart,
  truncateText,
} from "../../payload-policy.mjs";

export function extractUserRequestText(content) {
  if (!content) return null;
  const openTag = "<USER_REQUEST>";
  const closeTag = "</USER_REQUEST>";
  const startIndex = content.indexOf(openTag);
  if (startIndex >= 0) {
    const textStart = startIndex + openTag.length;
    const endIndex = content.indexOf(closeTag, textStart);
    const text = endIndex < 0 ? content.slice(textStart) : content.slice(textStart, endIndex);
    return text.trim() || null;
  }
  return String(content).trim() || null;
}

export function textPart(role, text) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  return {
    role,
    kind: "text",
    text: trimmed,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    metadata_json: role === "assistant" ? metadata({ type: "answer", format: "markdown" }) : null,
  };
}

export function reasoningPart(text) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  return {
    role: "assistant",
    kind: "text",
    text: trimmed,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: metadata({ type: "reasoning", format: "markdown" }, { source_type: "thinking" }),
    content_card: {
      schema_version: 1,
      kind: "antigravity.reasoning",
      semantic_role: "reasoning",
      renderer: "markdown",
    },
  };
}

export function displayTurns(turns) {
  // 合并前保留全部非空人类轮次（含 0 输出中断轮），由 mergeInterruptedTurns
  // 折叠后再通过 pruneEmptyTurns 统一清理未被合并的空轮与空系统轮。
  return turns
    .filter((turn) => hasSubstantiveTurnOutput(turn)
      || (turn?.prompt_kind !== "system" && Boolean(String(turn?.user_text ?? turn?.prompt ?? "").trim())))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}

export function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text).trim();
  cleaned = cleaned.replace(/<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned.split(/\r?\n/).map((line) => line.trim()).find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

export function titleFromUserText(userText) {
  return sanitizeSessionShortTitle(userText, 36);
}
