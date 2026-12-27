/**
 * @file Pure-source `host.*` helpers for Claude Code raw parsing (no node:* imports).
 */

export function compactObject(obj) {
  const out = {};
  for (const [key, value] of Object.entries(obj || {})) {
    if (value === undefined || value === null) continue;
    if (typeof value === "string" && !value) continue;
    out[key] = value;
  }
  return out;
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

export function stringField(obj, keys) {
  if (!obj || typeof obj !== "object") return null;
  for (const key of keys) {
    const value = obj[key];
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

export function nestedStringField(obj, keys) {
  if (!obj || typeof obj !== "object") return null;
  const direct = stringField(obj, keys);
  if (direct) return direct;
  for (const nestedKey of ["payload", "message", "item", "metadata", "params", "arguments"]) {
    const nested = obj[nestedKey];
    if (nested && typeof nested === "object" && !Array.isArray(nested)) {
      const found = stringField(nested, keys);
      if (found) return found;
    }
  }
  return null;
}

export function parseJsonString(value) {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  if (!trimmed || (!trimmed.startsWith("{") && !trimmed.startsWith("["))) return null;
  try {
    return JSON.parse(trimmed);
  } catch {
    return null;
  }
}

export function objectFlagTrue(value, keys) {
  if (!value || typeof value !== "object") return false;
  return keys.some((key) => value[key] === true);
}

export function valueContainsType(value, expectedType) {
  if (!Array.isArray(value)) return false;
  return value.some((item) => item && typeof item === "object" && item.type === expectedType);
}

export function compactJson(value) {
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value ?? "");
  }
}

export function joinPath(...parts) {
  const cleaned = [];
  for (const raw of parts) {
    const text = String(raw ?? "").replace(/\\/g, "/");
    if (!text) continue;
    if (cleaned.length === 0) {
      cleaned.push(text.replace(/\/+$/, "") || (text.startsWith("/") ? "/" : ""));
    } else {
      const trimmed = text.replace(/^\/+|\/+$/g, "");
      if (trimmed) cleaned.push(trimmed);
    }
  }
  return cleaned.join("/").replace(/\/{2,}/g, "/");
}

export function dirnameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  if (!unified || unified === "/") return unified || ".";
  const idx = unified.lastIndexOf("/");
  if (idx < 0) return ".";
  if (idx === 0) return "/";
  return unified.slice(0, idx);
}

export function basenameOf(filePath, suffix = "") {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  const base = idx >= 0 ? unified.slice(idx + 1) : unified;
  if (suffix && base.endsWith(suffix)) {
    return base.slice(0, -suffix.length);
  }
  return base;
}

export function safeStat(host, filePath) {
  if (!filePath) return null;
  try {
    const st = host.fs.stat(filePath);
    return st && st.exists ? st : null;
  } catch {
    return null;
  }
}

export function safeListDir(host, dirPath) {
  if (!dirPath) return [];
  try {
    return host.fs.listDir(dirPath) || [];
  } catch {
    return [];
  }
}

export function isSubagentSessionPath(filePath) {
  if (!filePath) return false;
  const norm = String(filePath).replace(/\\/g, "/").toLowerCase();
  return (
    norm.includes("/subagents/") ||
    norm.includes("/subagent/") ||
    norm.includes(".subagent.") ||
    norm.endsWith(".subagent.jsonl")
  );
}

export function isInternalExecutionPath(host, targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  if (host?.path?.isInternalExecutionPath?.(targetPath)) return true;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  return norm.includes("/.assetiweave/") || norm.endsWith("/.assetiweave");
}

export function collectJsonlFiles(host, root) {
  if (!root) return [];
  const st = safeStat(host, root);
  if (!st) return [];
  if (st.isFile) return root.endsWith(".jsonl") ? [root] : [];
  if (!st.isDir) return [];
  const files = [];
  const stack = [root];
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const entry of safeListDir(host, dir)) {
      if (entry.isDir) {
        stack.push(entry.path);
      } else if (entry.isFile && entry.name.endsWith(".jsonl")) {
        files.push(entry.path);
      }
    }
  }
  return files;
}

export function readStableJsonlLines(host, filePath) {
  const lines = [];
  let bytes = 0;
  host.fs.forEachJsonlLine(filePath, (line) => {
    lines.push(line);
    bytes += line.length + 1;
  });
  const st = safeStat(host, filePath);
  const versionToken = host.sha256(`${filePath}\0${st?.size ?? bytes}\0${st?.mtimeMs ?? 0}`);
  return { lines, versionToken, stat: st };
}

export function fileVersionToken(host, filePath, stat = null) {
  const st = stat ?? safeStat(host, filePath);
  return host.sha256(`${filePath}\0${st?.size ?? 0}\0${st?.mtimeMs ?? 0}`);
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

const IGNORED_CONTENT_TYPES = new Set([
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
]);

export function isIgnoredContentValue(value) {
  const type = stringField(value, ["type"]) ?? "";
  return IGNORED_CONTENT_TYPES.has(type)
    || value?.tool_use_id != null
    || value?.toolUseID != null
    || value?.call_id != null
    || value?.callID != null
    || value?.tool_name != null
    || value?.toolName != null;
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

export function realUserText(value, payload, role, recordType) {
  if (isIgnoredContentValue(value) || isIgnoredContentValue(payload)) return null;
  if (isUserToolResultMessage(payload)) return null;
  const messageLike = recordType === "message" || payload?.content != null || payload?.text != null;
  const boundary = (recordType === "user" && value.content != null) || (role === "user" && messageLike);
  if (!boundary) return null;
  const text = extractUserMessageText(payload);
  return text.trim() ? text.trim() : null;
}

export function toolText(value) {
  if (typeof value?.tool_output === "string") return value.tool_output;
  if (value?.tool_output != null) return compactJson(value.tool_output);
  if (typeof value?.output === "string") return value.output;
  if (typeof value?.content === "string") return value.content;
  return "";
}

export function toolInput(value) {
  const candidate = value?.tool_input ?? value?.input ?? value?.arguments ?? value?.args;
  return parseJsonString(candidate) ?? candidate ?? null;
}

export function unifiedDiffFromStructuredPatch(result) {
  const hunks = result?.structuredPatch ?? result?.structured_patch;
  const filePath = stringField(result, ["filePath", "file_path", "path"]);
  if (!filePath || !Array.isArray(hunks) || hunks.length === 0) return null;
  const gitPath = filePath.replace(/^[./\\]+/, "").replaceAll("\\", "/");
  const lines = [
    `diff --git a/${gitPath} b/${gitPath}`,
    `--- a/${gitPath}`,
    `+++ b/${gitPath}`,
  ];
  for (const hunk of hunks) {
    const oldStart = Number.isInteger(hunk?.oldStart) ? hunk.oldStart : 1;
    const oldLines = Number.isInteger(hunk?.oldLines) ? hunk.oldLines : 0;
    const newStart = Number.isInteger(hunk?.newStart) ? hunk.newStart : 1;
    const newLines = Number.isInteger(hunk?.newLines) ? hunk.newLines : 0;
    lines.push(`@@ -${oldStart},${oldLines} +${newStart},${newLines} @@`);
    if (Array.isArray(hunk?.lines)) lines.push(...hunk.lines.map((line) => String(line)));
  }
  return lines.join("\n");
}

export const FALLBACK_USAGE_MODEL = "claude-3-7-sonnet-20250219";

function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function accumulateTurnUsage(turn, value) {
  if (!turn) return;
  const usage = value?.message?.usage || value?.usage || value?.payload?.usage || value?.item?.usage;
  if (!usage || typeof usage !== "object") return;
  const delta = {
    input_tokens: tokenCount(usage.input_tokens),
    output_tokens: tokenCount(usage.output_tokens),
    cache_read_tokens: tokenCount(usage.cache_read_input_tokens ?? usage.cache_read_tokens),
    cache_write_tokens: tokenCount(usage.cache_creation_input_tokens ?? usage.cache_write_tokens),
    reasoning_tokens: tokenCount(usage.reasoning_tokens),
  };
  const total = delta.input_tokens + delta.output_tokens + delta.cache_read_tokens
    + delta.cache_write_tokens + delta.reasoning_tokens;
  if (total === 0) return;
  turn.usage ??= {
    input_tokens: 0,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    reasoning_tokens: 0,
    provider: "anthropic",
  };
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
}
