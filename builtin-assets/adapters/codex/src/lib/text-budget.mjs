import { metadata } from "./protocol.mjs";
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

export {
  BROWSE_OUTPUT_CONTEXT_LINES,
  BROWSE_OUTPUT_EDGE_LINES,
  MAX_BROWSE_OUTPUT_LINE_CHARS,
  MAX_COMPACTED_TOOL_TEXT_CHARS,
  MAX_ENVELOPE_PART_CHARS,
  MAX_HIGH_VALUE_PART_CHARS,
  MAX_PART_TEXT_CHARS,
  MAX_SECONDARY_PART_CHARS,
  MAX_STANDARD_PART_CHARS,
  SIGNAL_LINE_PATTERN,
  applyTextBudgets,
  browseLine,
  budgetTier,
  compactLowSignalToolOutput,
  compactToolTextForBrowsing,
  contentCardType,
  isHighPriorityBrowsePart,
  markPartCompactedForBrowsing,
  markPartTruncated,
  mergedRanges,
  truncateText,
} from "../../payload-policy.mjs";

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

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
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

/**
 * 创建标准文本 Part 节点的工厂函数
 * @param {string} role - 角色 ("user" | "assistant" | "system" | "tool")
 * @param {string} text - 消息文本
 * @returns {object|null} 构造出的 Part 对象
 */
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
