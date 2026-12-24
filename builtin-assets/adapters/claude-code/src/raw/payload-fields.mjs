/**
 * @file 原始 JSONL 事件字段与消息正文提取
 */
import {
  nestedStringField,
  objectFlagTrue,
  parseJsonString,
  stringField,
  valueContainsType,
} from "../lib/json.mjs";
import { compact } from "../lib/protocol.mjs";

export function eventPayload(value) {
  return value.item ?? value.message ?? value.msg ?? value.payload ?? value;
}

export function projectPathFromValue(value) {
  return nestedStringField(value, [
    "cwd",
    "workdir",
    "working_directory",
    "workingDirectory",
    "directory",
    "project_path",
    "projectPath",
  ]);
}

/**
 * 从顶层 JSONL 记录（而非仅嵌套 content[]）提取 Wire 协议标记。
 * 返回对象可直接送入共享协议帧引擎的 wireRules 匹配。
 */
export function wireFlagsFromRecord(value) {
  if (!value || typeof value !== "object") return {};
  const flags = {};
  const origin = value.origin;
  const originKind = typeof origin === "string"
    ? origin
    : (origin && typeof origin === "object" ? origin.kind : null);
  if (typeof originKind === "string" && originKind.trim()) {
    flags.origin = { kind: originKind.trim() };
  }
  const turnOrigin = value.turnOrigin ?? value.turn_origin;
  if (typeof turnOrigin === "string" && turnOrigin.trim()) flags.turnOrigin = turnOrigin.trim();
  const promptSource = value.promptSource ?? value.prompt_source;
  if (typeof promptSource === "string" && promptSource.trim()) flags.promptSource = promptSource.trim();
  if (value.isMeta === true || value.is_meta === true) flags.isMeta = true;
  if (value.isSynthetic === true || value.is_synthetic === true) flags.isSynthetic = true;
  if (value.isCompactSummary === true || value.is_compact_summary === true) flags.isCompactSummary = true;
  return flags;
}

export function roleOf(value) {
  return stringField(value, ["role"]) ?? stringField(value?.message, ["role"]);
}

export function isUserToolResultMessage(value) {
  return valueContainsType(value?.content, "tool_result");
}

export function contentItemsOfType(value, expectedType) {
  const content = value?.content;
  if (!Array.isArray(content)) return [];
  return content.filter((item) => item && typeof item === "object" && item.type === expectedType);
}

export function isIgnoredContentValue(value) {
  const type = stringField(value, ["type"]) ?? "";
  return [
    "attachment",
    "auth_status",
    "compaction",
    "compaction_summary",
    "context_compaction",
    "custom_tool_call",
    "custom_tool_call_output",
    "event_msg",
    "function_call",
    "function_call_output",
    "grouped_tool_use",
    "hook_result",
    "image_generation_call",
    "local_shell_call",
    "mcp_tool_call",
    "mcp_tool_call_output",
    "progress",
    "rate_limit_event",
    "reasoning",
    "result",
    "system",
    "tombstone",
    "tool_result",
    "tool_search_call",
    "tool_search_output",
    "tool_use",
    "tool_use_summary",
    "turn_context",
    "web_search_call",
  ].includes(type) || value?.tool_use_id != null || value?.toolUseID != null || value?.call_id != null || value?.callID != null || value?.tool_name != null || value?.toolName != null;
}

export function collectUserContentText(value, texts) {
  if (typeof value === "string") {
    if (value.trim()) texts.push(value);
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) collectUserContentText(item, texts);
    return;
  }
  if (!value || typeof value !== "object") return;
  const itemType = value.type ?? "";
  if (objectFlagTrue(value, ["synthetic", "ignored", "isSynthetic", "isMeta"])) return;
  if (["attachment", "file", "hook_result", "image", "input_image", "reasoning", "thinking", "tool_result", "tool_use"].includes(itemType)) return;
  if (["", "text", "input_text", "user", "message"].includes(itemType) && typeof value.text === "string") {
    if (value.text.trim()) texts.push(value.text);
    return;
  }
  if (typeof value.input_text === "string") {
    if (value.input_text.trim()) texts.push(value.input_text);
    return;
  }
  collectUserContentText(value.content, texts);
}

export function extractUserMessageText(value) {
  const texts = [];
  if (value?.content != null) collectUserContentText(value.content, texts);
  else if (typeof value?.text === "string") texts.push(value.text);
  return texts.join("\n\n").trim();
}

export function extractText(value) {
  const texts = [];
  collectUserContentText(value?.content ?? value?.text ?? value, texts);
  return texts.join("\n\n").trim();
}

export function extractReasoningText(value) {
  if (!value || typeof value !== "object") return "";
  const candidates = [value.thinking, value.reasoning, value.text, value.content];
  const texts = [];
  const collect = (candidate) => {
    if (typeof candidate === "string") {
      if (candidate.trim()) texts.push(candidate.trim());
      return;
    }
    if (Array.isArray(candidate)) {
      candidate.forEach(collect);
      return;
    }
    if (candidate && typeof candidate === "object") {
      collect(candidate.text ?? candidate.thinking ?? candidate.reasoning ?? candidate.content);
    }
  };
  candidates.forEach(collect);
  return [...new Set(texts)].join("\n\n").trim();
}

export function isMessageLikePayload(payload, recordType) {
  return recordType === "message" || payload?.content != null || payload?.text != null;
}

export function realUserText(value, payload, role, recordType) {
  if (isIgnoredContentValue(value) || isIgnoredContentValue(payload)) return null;
  if (isUserToolResultMessage(payload)) return null;
  const boundary = (recordType === "user" && value.content != null) || (role === "user" && isMessageLikePayload(payload, recordType));
  if (!boundary) return null;
  const text = extractUserMessageText(payload);
  return text.trim() ? text.trim() : null;
}

export function toolText(value) {
  if (typeof value?.tool_output === "string") return value.tool_output;
  if (value?.tool_output != null) return compact(value.tool_output);
  if (typeof value?.output === "string") return value.output;
  if (typeof value?.content === "string") return value.content;
  return "";
}

export function toolInput(value) {
  const candidate = value?.tool_input ?? value?.input ?? value?.arguments ?? value?.args;
  return parseJsonString(candidate) ?? candidate ?? null;
}
