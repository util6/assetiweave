import { normalizeSessionPayload } from "../../payload-policy.mjs";
import { parseJsonValue } from "./json-text.mjs";
import { metadata } from "./protocol.mjs";
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

/** 单条 Part 节点的文本最大字符数上限 (96KB)，超长则触发截断规则 */
export const MAX_PART_TEXT_CHARS = 96 * 1024;

/** 单个 Session 允许提取的最大文本总预算 (384KB)，防止超大日志耗尽内存 */
export const MAX_SESSION_TEXT_CHARS = 384 * 1024;

/** 经过低信号算法压缩后的 Tool 文本最大允许预算 (24KB) */
export const MAX_COMPACTED_TOOL_TEXT_CHARS = 24 * 1024;

/** 为标准 Part 节点预留的最少保证文本字符数 (96KB) */
export const MIN_STANDARD_SESSION_TEXT_CHARS = 96 * 1024;

/** 每条最终回答的独立保底字符配额：不与 reasoning / prompt_envelope 争抢，绝不截断为 ""。 */
export const MIN_ANSWER_CHARS = 2048;

/** 在压缩终端输出日志时，头部与尾部各自保留的完整行数 */
export const BROWSE_OUTPUT_EDGE_LINES = 24;

/** 在命中高信号匹配行 (如 Error/Warning) 时，围绕该行前后提取的上下文行数 */
export const BROWSE_OUTPUT_CONTEXT_LINES = 2;

/** 浏览窗口中单行终端文本的最大允许字符数上限 (1200 字符) */
export const MAX_BROWSE_OUTPUT_LINE_CHARS = 1200;

/**
 * 识别关键错误、异常与高信号日志信息的正则表达式模式；
 * 当终端输出文本超长时，低信号压缩算法会优先保留匹配此正则的行及其前后上下文。
 */
export const SIGNAL_LINE_PATTERN =
  /\b(error|failed|failure|panic|exception|traceback|warning|warn|denied|not found|cannot|could not|timeout|timed out|exit code|failures?|caused by|compilation|syntaxerror|typeerror|referenceerror|assertionerror)\b|error\[[A-Za-z0-9_-]+\]|\b[A-Za-z0-9_./-]+:\d+:\d+\b/i;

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

/**
 * 根据指定最大字符配额截断超长文本
 * @param {unknown} value - 输入原始文本
 * @param {number} maxChars - 允许的最大字符配额
 * @returns {{ text: string, truncated: boolean, originalChars: number }} 截断后的文本对象
 */
export function truncateText(value, maxChars) {
  const text = String(value ?? "");
  if (text.length <= maxChars) return { text, truncated: false, originalChars: text.length };
  return {
    text: maxChars > 0 ? text.slice(0, maxChars).trimEnd() : "",
    truncated: true,
    originalChars: text.length,
  };
}

/**
 * 在 Part 的 `metadata_json` 中打上 `truncated: true` 标记及原始字符数统计信息
 * @param {object} part - 目标 Part 节点
 * @param {number} originalChars - 原始字符总数
 * @param {number} budget - 分配的字符配额
 */
export function markPartTruncated(part, originalChars, budget) {
  const metadataValue = parseJsonValue(part.metadata_json) ?? {};
  metadataValue.truncated = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part.text ?? "").length;
  metadataValue.display_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

/**
 * 在 Part 的 `metadata_json` 中打上 `compacted_for_browsing: true` 低信号文本压缩标记
 * @param {object} part - 目标 Part 节点
 * @param {number} originalChars - 压缩前的原始字符数
 * @param {number} budget - 压缩配额字符数
 */
export function markPartCompactedForBrowsing(part, originalChars, budget) {
  const metadataValue = parseJsonValue(part.metadata_json) ?? {};
  metadataValue.truncated = true;
  metadataValue.compacted_for_browsing = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part.text ?? "").length;
  metadataValue.compaction_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

/**
 * 获取 Part 卡片对应内容的类型名称 (如 answer, code, command, result)
 * @param {object} part - 目标 Part 节点
 * @returns {string|null} 卡片类型名称或 null
 */
export function contentCardType(part) {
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
 * @param {object} part - Part 节点
 * @returns {"answer"|"secondary"|"standard"}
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

/**
 * 判断 Part 节点是否为最高优先级最终回答节点。
 * @param {object} part - Part 节点
 * @returns {boolean}
 */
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

/**
 * 裁剪单行过长文本，防止前端终端行渲染崩溃
 * @param {unknown} value - 行文本
 * @returns {string} 裁剪后的行
 */
export function browseLine(value) {
  const text = String(value ?? "");
  if (text.length <= MAX_BROWSE_OUTPUT_LINE_CHARS) return text;
  return `${text.slice(0, MAX_BROWSE_OUTPUT_LINE_CHARS)} [line truncated]`;
}

/**
 * 将区间有重叠或连续的多个索引区间合并为一个完整的无重叠区间列表
 * @param {Array<{start: number, end: number}>} ranges - 输入的区间数组
 * @returns {Array<{start: number, end: number}>} 合并后的区间数组
 */
export function mergedRanges(ranges) {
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

/**
 * 【低信号文本智能压缩算法】：
 * 1. 保留日志头部与尾部各自 24 行；
 * 2. 通过正则表达式 `SIGNAL_LINE_PATTERN` 扫描并匹配包含 Error, Warning, Panic 等关键词的关键行；
 * 3. 提取这些关键行前后 2 行的上下文切片，并合并为保留区间；
 * 4. 其它低信号冗余行将被替换为 `... omitted N low-signal lines ...` 提示，大幅压缩文本体积同时保留核心故障诊断线索。
 *
 * @param {unknown} value - 原始 Tool 输出文本
 * @param {number} maxChars - 压缩目标预算上限
 * @returns {{ text: string, compacted: boolean, originalChars: number }} 压缩结果
 */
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

/**
 * 遍历 Session 全部 Part 节点，对低于阈值的超长 Tool / Result 输出应用 `compactToolTextForBrowsing` 低信号压缩
 * @param {object} session - Session 目标对象
 */
export function compactLowSignalToolOutput(session) {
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

/**
 * 【全局文本配额分配与应用函数】：顺序执行低信号压缩、字符总预算计算与Part文本截断应用
 * @param {object} session - Session 目标对象
 * @returns {object} 处理完毕的 Session 对象
 */
export function applyTextBudgets(session) {
  compactLowSignalToolOutput(session);
  const entries = [];
  for (const turn of session.turns) {
    for (const part of turn.parts) {
      if (typeof part.text !== "string" || !part.text) continue;
      if (part.content_card?.renderer === "diff") continue;
      entries.push({ part, tier: budgetTier(part), length: part.text.length, budget: 0 });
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
  return normalizeSessionPayload(session);
}

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

export function displayTurns(turns) {
  // 宿主注入的上下文行（如 "Repository context only"）没有内容事实，若后面还有
  // 真实提问轮次就不能占一个物理轮次号；但最后一轮真实人类提问即使是尚未回答
  // 也要保留，否则 "1 次人类提问 = 1 个 Turn" 和占位子会话都会丢。
  const lastIndex = turns.length - 1;
  return turns
    .filter((turn, index) => hasSubstantiveTurnOutput(turn)
      || (index === lastIndex && turn.prompt_kind !== "system"))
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
