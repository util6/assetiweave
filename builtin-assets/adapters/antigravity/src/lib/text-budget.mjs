import { metadata, parseJsonValue } from "./protocol.mjs";
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

export const MAX_PART_TEXT_CHARS = 96 * 1024;
export const MAX_SESSION_TEXT_CHARS = 384 * 1024;
export const MAX_COMPACTED_TOOL_TEXT_CHARS = 24 * 1024;
export const MIN_STANDARD_SESSION_TEXT_CHARS = 96 * 1024;
/** 每条最终回答的独立保底字符配额：不与 reasoning / prompt_envelope 争抢，绝不截断为 ""。 */
export const MIN_ANSWER_CHARS = 2048;
const BROWSE_OUTPUT_EDGE_LINES = 24;
const BROWSE_OUTPUT_CONTEXT_LINES = 2;
const MAX_BROWSE_OUTPUT_LINE_CHARS = 1200;
const SIGNAL_LINE_PATTERN =
  /\b(error|failed|failure|panic|exception|traceback|warning|warn|denied|not found|cannot|could not|timeout|timed out|exit code|failures?|caused by|compilation|syntaxerror|typeerror|referenceerror|assertionerror)\b|error\[[A-Za-z0-9_-]+\]|\b[A-Za-z0-9_./-]+:\d+:\d+\b/i;

export function truncateText(value, maxChars) {
  const text = String(value ?? "");
  if (text.length <= maxChars) return { text, truncated: false, originalChars: text.length };
  return {
    text: maxChars > 0 ? text.slice(0, maxChars).trimEnd() : "",
    truncated: true,
    originalChars: text.length,
  };
}

function markPartTruncated(part, originalChars, budget) {
  const metadataValue = parseJsonValue(part.metadata_json) ?? {};
  metadataValue.truncated = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part.text ?? "").length;
  metadataValue.display_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

function markPartCompactedForBrowsing(part, originalChars, budget) {
  const metadataValue = parseJsonValue(part.metadata_json) ?? {};
  metadataValue.truncated = true;
  metadataValue.compacted_for_browsing = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part.text ?? "").length;
  metadataValue.compaction_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

function contentCardType(part) {
  const kind = part?.content_card?.kind;
  if (typeof kind === "string" && kind.includes(".")) {
    return kind.split(".").slice(1).join(".");
  }
  const metadataValue = parseJsonValue(part.metadata_json);
  const card = metadataValue?.content_card ?? metadataValue?.contentCard;
  const type = card && typeof card === "object" && !Array.isArray(card) ? card.type : null;
  return typeof type === "string" ? type : null;
}

/**
 * 三层文本预算优先级：
 *   answer    最终回答层（独立保底配额，不与 reasoning / prompt_envelope 争抢）
 *   secondary 计划 / 代码 / 思考层（reasoning 与 prompt_envelope 明确降出回答层）
 *   standard  标准工具输出层
 */
export function budgetTier(part) {
  const metadataValue = parseJsonValue(part?.metadata_json) ?? {};
  if (metadataValue.is_final_answer === true) return "answer";
  const type = contentCardType(part);
  const semanticRole = part?.content_card?.semantic_role
    ?? metadataValue?.content_card?.semantic_role
    ?? null;
  const cardKind = part?.content_card?.kind ?? metadataValue?.content_card?.kind ?? "";
  if (semanticRole === "reasoning" || type === "reasoning" || metadataValue.type === "reasoning") {
    return "secondary";
  }
  if (cardKind === "prompt_envelope" || metadataValue.prompt_envelope === true || type === "prompt_envelope") {
    return "secondary";
  }
  if (semanticRole === "plan" || type === "plan" || type === "code") return "secondary";
  if (cardKind.endsWith(".answer")) return "answer";
  if (part?.role === "assistant" && (type === "answer" || (part.kind === "text" && !part.content_card && !type))) {
    return "answer";
  }
  return "standard";
}

export function isHighPriorityBrowsePart(part) {
  return budgetTier(part) === "answer";
}

function assignAnswerBudgets(entries) {
  const answers = entries.filter((entry) => entry.tier === "answer");
  if (answers.length === 0) return 0;
  const floorCap = Math.min(MIN_ANSWER_CHARS, Math.max(1, Math.floor(MAX_SESSION_TEXT_CHARS / answers.length)));
  let reserved = 0;
  for (const entry of answers) {
    entry.budget = Math.min(entry.length, floorCap);
    reserved += entry.budget;
  }
  return reserved;
}

function allocateBudget(entries) {
  const answerReserved = assignAnswerBudgets(entries);
  let remaining = Math.max(0, MAX_SESSION_TEXT_CHARS - answerReserved);
  const standardTotal = entries
    .filter((entry) => entry.tier === "standard")
    .reduce((sum, entry) => sum + Math.min(MAX_PART_TEXT_CHARS, entry.length), 0);
  const standardReserve = Math.min(standardTotal, MIN_STANDARD_SESSION_TEXT_CHARS, remaining);
  remaining -= standardReserve;
  // 回答层额外配额优先于计划/思考层。
  for (const entry of entries) {
    if (entry.tier !== "answer") continue;
    const cap = Math.min(MAX_PART_TEXT_CHARS, entry.length);
    const extra = Math.min(Math.max(0, cap - entry.budget), remaining);
    entry.budget += extra;
    remaining -= extra;
  }
  let standardRemaining = standardReserve;
  for (const entry of entries) {
    if (entry.tier !== "standard") continue;
    const cap = Math.min(MAX_PART_TEXT_CHARS, entry.length);
    entry.budget = Math.min(cap, standardRemaining);
    standardRemaining -= entry.budget;
  }
  let secondaryRemaining = remaining;
  for (const entry of entries) {
    if (entry.tier !== "secondary") continue;
    const cap = Math.min(MAX_PART_TEXT_CHARS, entry.length);
    entry.budget = Math.min(cap, secondaryRemaining);
    secondaryRemaining -= entry.budget;
  }
}

function browseLine(value) {
  const text = String(value ?? "");
  if (text.length <= MAX_BROWSE_OUTPUT_LINE_CHARS) return text;
  return `${text.slice(0, MAX_BROWSE_OUTPUT_LINE_CHARS)} [line truncated]`;
}

function mergedRanges(ranges) {
  return ranges
    .filter((range) => range.end > range.start)
    .sort((a, b) => a.start - b.start)
    .reduce((merged, range) => {
      const previous = merged.at(-1);
      if (!previous || range.start > previous.end) {
        merged.push({ ...range });
      } else {
        previous.end = Math.max(previous.end, range.end);
      }
      return merged;
    }, []);
}

export function compactToolTextForBrowsing(value, maxChars) {
  const text = String(value ?? "");
  if (text.length <= maxChars) return { text, compacted: false, originalChars: text.length };

  const lines = text.split(/\r?\n/);
  const ranges = [
    { start: 0, end: Math.min(BROWSE_OUTPUT_EDGE_LINES, lines.length) },
    { start: Math.max(0, lines.length - BROWSE_OUTPUT_EDGE_LINES), end: lines.length },
  ];
  lines.forEach((line, index) => {
    if (!SIGNAL_LINE_PATTERN.test(line)) return;
    ranges.push({
      start: Math.max(0, index - BROWSE_OUTPUT_CONTEXT_LINES),
      end: Math.min(lines.length, index + BROWSE_OUTPUT_CONTEXT_LINES + 1),
    });
  });

  const budget = Math.max(0, maxChars);
  const pieces = [];
  let previousEnd = 0;
  for (const range of mergedRanges(ranges)) {
    const prefix = range.start > previousEnd ? `\n... omitted ${range.start - previousEnd} low-signal lines ...\n` : "";
    const block = `${prefix}${lines.slice(range.start, range.end).map(browseLine).join("\n")}`;
    const candidate = `${pieces.join("\n")}${pieces.length ? "\n" : ""}${block}`;
    if (candidate.length > budget) break;
    pieces.push(block);
    previousEnd = range.end;
  }
  const compacted = pieces.join("\n") || text.slice(0, budget).trimEnd();
  return { text: compacted, compacted: true, originalChars: text.length };
}

function compactLowSignalToolOutput(session) {
  for (const turn of session.turns) {
    for (const part of turn.parts) {
      if (typeof part.text !== "string" || !part.text) continue;
      if (part.content_card?.renderer === "diff") continue;
      if (part.content_card?.semantic_role === "plan") continue;
      const type = contentCardType(part);
      if (type === "plan") continue;
      if (part.role !== "tool" && type !== "result" && type !== "tool") continue;
      const compacted = compactToolTextForBrowsing(part.text, MAX_COMPACTED_TOOL_TEXT_CHARS);
      if (!compacted.compacted) continue;
      part.text = compacted.text;
      markPartCompactedForBrowsing(part, compacted.originalChars, MAX_COMPACTED_TOOL_TEXT_CHARS);
    }
  }
}

export function applyTextBudgets(session) {
  compactLowSignalToolOutput(session);
  const entries = [];
  for (const turn of session.turns) {
    for (const part of turn.parts) {
      if (typeof part.text !== "string" || !part.text) continue;
      if (part.content_card?.renderer === "diff") continue;
      entries.push({
        part,
        tier: budgetTier(part),
        length: part.text.length,
        budget: 0,
      });
    }
  }
  allocateBudget(entries);
  for (const entry of entries) {
    const original = entry.part.text;
    const maxChars = Math.max(0, Math.min(MAX_PART_TEXT_CHARS, entry.budget));
    const truncated = truncateText(original, maxChars);
    entry.part.text = truncated.text;
    if (truncated.truncated || original.length !== entry.part.text.length) {
      markPartTruncated(entry.part, truncated.originalChars, maxChars);
    }
  }
  return session;
}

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
