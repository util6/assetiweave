/**
 * @file Pass 07: Four-tier per-Part text safety budget valve and low-signal browse compaction.
 * Respects self-describing `content_card.budget_tier` and `content_card.semantic_role` first.
 */
import { parseMetadata } from "../shared/meta-and-diff.mjs";
import { isSkillPart } from "../shared/part-predicates.mjs";

export const MAX_COMPACTED_TOOL_TEXT_CHARS = 24 * 1024;
export const MAX_ENVELOPE_PART_CHARS = 64 * 1024;
export const MAX_STANDARD_PART_CHARS = 96 * 1024;
export const MAX_PART_TEXT_CHARS = MAX_STANDARD_PART_CHARS;
export const MAX_SECONDARY_PART_CHARS = 512 * 1024;
export const MAX_HIGH_VALUE_PART_CHARS = 1024 * 1024;

export const BROWSE_OUTPUT_EDGE_LINES = 24;
export const BROWSE_OUTPUT_CONTEXT_LINES = 2;
export const MAX_BROWSE_OUTPUT_LINE_CHARS = 1200;

export const SIGNAL_LINE_PATTERN =
  /\b(error|failed|failure|panic|exception|traceback|warning|warn|denied|not found|cannot|could not|timeout|timed out|exit code|failures?|caused by|compilation|syntaxerror|typeerror|referenceerror|assertionerror)\b|error\[[A-Za-z0-9_-]+\]|\b[A-Za-z0-9_./-]+:\d+:\d+\b/i;

const VALID_BUDGET_TIERS = new Set(["answer", "secondary", "envelope", "standard"]);

export function truncateText(value, maxChars) {
  const text = String(value ?? "");
  if (text.length <= maxChars) return { text, truncated: false, originalChars: text.length };
  return {
    text: maxChars > 0 ? text.slice(0, maxChars).trimEnd() : "",
    truncated: true,
    originalChars: text.length,
  };
}

export function markPartTruncated(part, originalChars, budget) {
  const metadataValue = parseMetadata(part?.metadata_json);
  metadataValue.truncated = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part?.text ?? "").length;
  metadataValue.display_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

export function markPartCompactedForBrowsing(part, originalChars, budget) {
  const metadataValue = parseMetadata(part?.metadata_json);
  metadataValue.truncated = true;
  metadataValue.compacted_for_browsing = true;
  metadataValue.original_chars = Math.max(Number(metadataValue.original_chars) || 0, originalChars);
  metadataValue.display_chars = String(part?.text ?? "").length;
  metadataValue.compaction_budget_chars = budget;
  part.metadata_json = JSON.stringify(metadataValue);
}

export function contentCardType(part) {
  const kind = part?.content_card?.kind;
  if (typeof kind === "string" && kind.includes(".")) {
    return kind.split(".").slice(1).join(".");
  }
  const metadataValue = parseMetadata(part?.metadata_json);
  const card = metadataValue?.content_card ?? metadataValue?.contentCard;
  const type = card && typeof card === "object" && !Array.isArray(card) ? card.type : null;
  return typeof type === "string" ? type : null;
}

export function budgetTier(part) {
  const explicitTier = part?.content_card?.budget_tier;
  if (typeof explicitTier === "string" && VALID_BUDGET_TIERS.has(explicitTier)) {
    return explicitTier;
  }
  const metadataValue = parseMetadata(part?.metadata_json);
  const metaTier = metadataValue?.content_card?.budget_tier;
  if (typeof metaTier === "string" && VALID_BUDGET_TIERS.has(metaTier)) {
    return metaTier;
  }
  const type = contentCardType(part);
  const semanticRole = part?.content_card?.semantic_role ?? metadataValue?.content_card?.semantic_role ?? null;
  const cardKind = String(part?.content_card?.kind ?? metadataValue?.content_card?.kind ?? "");

  if (
    metadataValue.is_final_answer === true ||
    semanticRole === "answer" ||
    cardKind.endsWith(".answer") ||
    part?.role === "user"
  ) {
    return "answer";
  }
  if (
    cardKind === "prompt_envelope" ||
    semanticRole === "envelope" ||
    metadataValue.prompt_envelope === true ||
    type === "prompt_envelope" ||
    metadataValue.type === "protocol_frame"
  ) {
    return "envelope";
  }
  if (
    isSkillPart(part) ||
    semanticRole === "reasoning" ||
    semanticRole === "plan" ||
    semanticRole === "code" ||
    type === "reasoning" ||
    type === "plan" ||
    type === "code" ||
    metadataValue.type === "reasoning"
  ) {
    return "secondary";
  }
  if (part?.role === "assistant" && (type === "answer" || (part.kind === "text" && !part.content_card && !type))) {
    return "answer";
  }
  return "standard";
}

export function isHighPriorityBrowsePart(part) {
  return budgetTier(part) === "answer";
}

export function partSafetyBudget(part) {
  const tier = budgetTier(part);
  if (tier === "answer") return MAX_HIGH_VALUE_PART_CHARS;
  if (tier === "secondary") return MAX_SECONDARY_PART_CHARS;
  if (tier === "envelope") return MAX_ENVELOPE_PART_CHARS;
  return MAX_STANDARD_PART_CHARS;
}

export function browseLine(value) {
  const text = String(value ?? "");
  if (text.length <= MAX_BROWSE_OUTPUT_LINE_CHARS) return text;
  return `${text.slice(0, MAX_BROWSE_OUTPUT_LINE_CHARS)} [line truncated]`;
}

export function mergedRanges(ranges) {
  return ranges
    .filter((range) => range.end > range.start)
    .sort((a, b) => a.start - b.start)
    .reduce((merged, range) => {
      const previous = merged.at(-1);
      if (!previous || range.start > previous.end) merged.push({ ...range });
      else previous.end = Math.max(previous.end, range.end);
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
  let currentLen = 0;
  let previousEnd = 0;
  for (const range of mergedRanges(ranges)) {
    const prefix = range.start > previousEnd ? `\n... omitted ${range.start - previousEnd} low-signal lines ...\n` : "";
    const block = `${prefix}${lines.slice(range.start, range.end).map(browseLine).join("\n")}`;
    const nextLen = currentLen + (pieces.length > 0 ? 1 : 0) + block.length;
    if (nextLen > budget) break;
    pieces.push(block);
    currentLen = nextLen;
    previousEnd = range.end;
  }
  const compacted = pieces.join("\n") || text.slice(0, budget).trimEnd();
  return { text: compacted, compacted: true, originalChars: text.length };
}

export function compactLowSignalToolOutput(session) {
  if (!session || !Array.isArray(session.turns)) return session;
  for (const turn of session.turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (typeof part?.text !== "string" || !part.text) continue;
      if (part.content_card?.renderer === "diff" || part.kind === "file_change") continue;
      if (part.content_card?.semantic_role === "plan") continue;
      if (part.content_card?.semantic_role === "ambient") continue;
      if (isSkillPart(part)) continue;
      if (budgetTier(part) === "envelope") continue;
      const type = contentCardType(part);
      if (type === "plan") continue;
      if (part.role !== "tool" && type !== "result" && type !== "tool") continue;
      const compacted = compactToolTextForBrowsing(part.text, MAX_COMPACTED_TOOL_TEXT_CHARS);
      if (!compacted.compacted) continue;
      part.text = compacted.text;
      markPartCompactedForBrowsing(part, compacted.originalChars, MAX_COMPACTED_TOOL_TEXT_CHARS);
    }
  }
  return session;
}

export function applyTextBudgets(session) {
  if (!session || !Array.isArray(session.turns)) return session;
  compactLowSignalToolOutput(session);
  for (const turn of session.turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (typeof part?.text !== "string" || !part.text) continue;
      if (part.content_card?.renderer === "diff" || part.kind === "file_change") continue;
      const maxChars = partSafetyBudget(part);
      if (part.text.length <= maxChars) continue;
      const truncated = truncateText(part.text, maxChars);
      part.text = truncated.text;
      if (truncated.truncated) {
        markPartTruncated(part, truncated.originalChars, maxChars);
      }
    }
  }
  return session;
}

export function run(sessions) {
  for (const session of sessions) {
    applyTextBudgets(session);
  }
  return sessions;
}

export const textBudgetPass = Object.freeze({
  id: "text-budget",
  after: Object.freeze(["execution-and-diff", "ambient-and-reasoning"]),
  run,
});
