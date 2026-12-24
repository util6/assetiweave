import { createHash } from "node:crypto";

export const CONTENT_CARD_SCHEMA_VERSION = "opencode-content-cards-v9";

export function normalizeTimestamp(value) {
  if (value == null) return null;
  if (typeof value === "number") {
    if (!Number.isFinite(value)) return null;
    const ms = Math.abs(value) >= 1e11 ? value : Math.abs(value) >= 1e9 ? value * 1000 : null;
    if (ms === null) return String(value);
    const date = new Date(ms);
    return Number.isNaN(date.getTime()) ? String(value) : date.toISOString();
  }
  const text = String(value).trim();
  if (!text) return null;
  if (/^\d{10,16}$/.test(text)) {
    const num = Number(text);
    if (Number.isFinite(num)) {
      const ms = num >= 1e11 ? num : num * 1000;
      const date = new Date(ms);
      if (!Number.isNaN(date.getTime())) return date.toISOString();
    }
  }
  return text;
}

export function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

export function fail(message) {
  emit("error", { message });
  emit("complete", { item: {} });
}

export function emitProgress(progress = {}) {
  emit("progress", {
    progress: {
      stage: progress.stage ?? "reading",
      operation: progress.operation ?? "scanning",
      worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
      path: progress.path,
      current: progress.current,
      total: progress.total,
    },
  });
}

export function emitWarning(message) {
  emit("warning", { message });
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

export function sessionVersionToken(row) {
  return createHash("sha256")
    .update(CONTENT_CARD_SCHEMA_VERSION)
    .update("\0")
    .update(String(row.id))
    .update("\0")
    .update(String(row.updated_at ?? ""))
    .update("\0")
    .update(String(row.message_version ?? 0))
    .update("\0")
    .update(String(row.part_version ?? 0))
    .digest("hex");
}

export function parseJson(text) {
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function integerValue(value) {
  if (Number.isInteger(value)) return value;
  if (typeof value === "string" && /^-?\d+$/.test(value.trim())) return Number(value);
  return null;
}

export function smallMetadata(value) {
  if (!value || typeof value !== "object") return {};
  return compactObject({
    source_type: value.type ?? value.kind,
    tool: value.tool,
    title: value.title,
    description: value.description,
  });
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

// ADR-0022：父会话里 1 次人类提问 = 1 个真实轮次，子代理只留锚点 Part，
// 因此这里不再按 turn_kind / parent_turn_id 保留伪轮次。
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

export function displayTurns(turns) {
  // 宿主注入的上下文行（如 "Repository context only"）没有内容事实，若后面还有
  // 真实提问轮次就不能占一个物理轮次号；但最后一轮即使是尚未回答的提问也要保留，
  // 否则 "1 次人类提问 = 1 个 Turn" 和占位子会话都会丢。
  const lastIndex = turns.length - 1;
  return turns
    .filter((turn, index) => hasSubstantiveTurnOutput(turn)
      || (index === lastIndex && turn.prompt_kind !== "system"))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}
