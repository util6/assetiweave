/**
 * @file 文本 Part 构造、轮次展示裁剪与会话标题解析
 */
import path from "node:path";
import { metadata } from "./protocol.mjs";
import { hasSubstantiveTurnOutput } from "../domain/protocol-runtime.mjs";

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

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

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

export function titleFromFile(filePath) {
  const parentName = path.basename(path.dirname(filePath));
  return parentName ? parentName.replaceAll("-", "/") : null;
}

export function resolveSessionTitle(parsed, turns, filePath) {
  if (parsed?.title?.trim()) return parsed.title.trim();
  if (parsed?.summary?.trim()) return sanitizeSessionShortTitle(parsed.summary);
  const promptTitle = sanitizeSessionShortTitle(turns[0]?.user_text);
  if (promptTitle) return promptTitle;
  return titleFromFile(filePath);
}
