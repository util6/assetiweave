/**
 * @file Raw tool call, result, reasoning, and assistant message part constructors.
 * Emits `metadata.tool_input` on non-Bash calls so shared `cleaning/` Pass 05 performs
 * ambient compaction and failure isolation without duplicating ambient rules here.
 */
import {
  compactJson,
  compactObject,
  extractReasoningText,
  extractText,
  isIgnoredContentValue,
  projectPathFromValue,
  stringField,
  toolInput,
  toolText,
  unifiedDiffFromStructuredPatch,
} from "./payload-fields.mjs";

const AMBIENT_CANDIDATE_TOOLS = new Set([
  "read", "view", "read_file", "view_file",
  "view_file_outline", "read_file_outline",
  "ls", "list", "listdir", "list_dir", "list_directory", "read_dir",
  "webfetch", "web_fetch", "fetch_web_page", "read_url_content", "read_resource",
  "grep", "grep_search", "search", "find_in_files",
  "glob", "find", "find_files", "find_by_name", "file_search", "locate_files",
  "websearch", "web_search", "search_web", "search_docs",
]);

function answerTextPart(role, text) {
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
    metadata_json: role === "assistant"
      ? JSON.stringify({ type: "answer", format: "markdown" })
      : null,
    ...(role === "assistant"
      ? {
          content_card: {
            schema_version: 1,
            kind: "claude-code.answer",
            semantic_role: "answer",
            renderer: "markdown",
          },
        }
      : {}),
  };
}

export function reasoningPart(value) {
  const text = extractReasoningText(value);
  if (!text) return null;
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    content_card: {
      schema_version: 1,
      kind: "claude-code.reasoning",
      semantic_role: "reasoning",
      renderer: "markdown",
    },
    metadata_json: JSON.stringify({ source_type: value.type }),
  };
}

function compactToolMetadata(value, extra = {}) {
  return compactObject({
    type: stringField(value, ["type"]),
    id: stringField(value, ["id", "uuid", "call_id", "callID"]),
    tool_use_id: stringField(value, ["tool_use_id", "toolUseID"]),
    name: stringField(value, ["tool_name", "toolName", "name"]),
    ...extra,
  });
}

function sourceExecutionId(value) {
  const candidate = stringField(value, ["tool_use_id", "toolUseID", "id", "uuid", "call_id", "callID"]);
  return candidate?.trim() || null;
}

function executionKindForTool(toolName) {
  const normalized = String(toolName ?? "").trim().toLowerCase();
  if (/^(read|view|list|ls)/.test(normalized)) return "read";
  if (/^(grep|glob|search|find)/.test(normalized)) return "search";
  if (/^(edit|write|patch|notebookedit)/.test(normalized)) return "file_change";
  if (/^(bash|shell|exec|command)/.test(normalized)) return "shell";
  return null;
}

function toolFilePath(input) {
  return stringField(input, ["file_path", "filePath", "path", "AbsolutePath"])
    ?? projectPathFromValue(input)
    ?? null;
}

function toolLineRange(input) {
  const lineStart = Number.isInteger(input?.offset)
    ? input.offset
    : Number.isInteger(input?.line_start)
      ? input.line_start
      : Number.isInteger(input?.lineStart)
        ? input.lineStart
        : null;
  const limit = Number.isInteger(input?.limit) ? input.limit : null;
  const lineEnd = Number.isInteger(input?.line_end)
    ? input.line_end
    : Number.isInteger(input?.lineEnd)
      ? input.lineEnd
      : lineStart != null && limit != null && limit > 0
        ? lineStart + limit - 1
        : null;
  return { lineStart, lineEnd, limit };
}

export function toolUsePart(value, parent = null) {
  const toolName = stringField(value, ["tool_name", "toolName", "name"]);
  const input = toolInput(value);
  const command = stringField(input, ["command"]) ?? stringField(value, ["command", "cmd"]);
  const cwd = projectPathFromValue(input) ?? projectPathFromValue(value) ?? projectPathFromValue(parent) ?? null;
  const executionKind = executionKindForTool(toolName);
  const filePath = toolFilePath(input);
  const range = toolLineRange(input);
  const lowerTool = String(toolName ?? "").trim().toLowerCase();
  const passToolInput = Boolean(
    lowerTool
    && lowerTool !== "bash"
    && AMBIENT_CANDIDATE_TOOLS.has(lowerTool)
    && input
    && typeof input === "object"
    && !Array.isArray(input),
  );

  const executionCommand = command?.trim() || filePath;
  const rawDescription = stringField(input, ["description", "desc"]);
  const commandLabel = rawDescription?.trim() || toolName || null;

  if (executionKind && executionCommand?.trim()) {
    return [{
      role: "tool",
      kind: "command",
      tool_name: toolName || undefined,
      text: null,
      language: null,
      command: executionCommand,
      cwd,
      status: null,
      exit_code: null,
      source_execution_id: sourceExecutionId(value),
      command_label: commandLabel,
      content_card: {
        schema_version: 1,
        kind: "claude-code.command",
        semantic_role: "command",
        renderer: "command",
      },
      metadata_json: JSON.stringify(compactObject({
        type: "command",
        cwd,
        ...compactToolMetadata(value),
        source_type: toolName,
        tool_name: toolName,
        execution_kind: executionKind,
        file_path: filePath,
        line_start: range.lineStart,
        line_end: range.lineEnd,
        line_limit: range.limit,
        command_label: commandLabel,
        ...(passToolInput ? { tool_input: input } : {}),
      })),
    }];
  }

  const inputText = input == null
    ? ""
    : typeof input === "string"
      ? input
      : JSON.stringify(input, null, 2);
  const text = [toolName ? `Tool: ${toolName}` : "Tool", inputText].filter((entry) => entry.trim()).join("\n\n");
  if (!text.trim()) return [];
  return [{
    role: "tool",
    kind: "tool",
    tool_name: toolName || undefined,
    text,
    language: null,
    command: null,
    cwd,
    status: null,
    exit_code: null,
    source_execution_id: sourceExecutionId(value),
    content_card: {
      schema_version: 1,
      kind: "claude-code.tool",
      semantic_role: "tool",
      renderer: "plain",
    },
    metadata_json: JSON.stringify(compactObject({
      type: "tool",
      format: input && typeof input === "object" ? "json" : "plain",
      ...compactToolMetadata(value),
      source_type: toolName,
      tool_name: toolName,
      ...(passToolInput ? { tool_input: input } : {}),
    })),
  }];
}

function toolResultText(value, parent) {
  if (typeof value?.content === "string") return value.content;
  if (Array.isArray(value?.content)) return extractText({ content: value.content });
  const result = parent?.toolUseResult ?? parent?.tool_use_result;
  if (typeof result?.stdout === "string" || typeof result?.stderr === "string") {
    return [result.stdout, result.stderr].filter((entry) => typeof entry === "string" && entry.trim()).join("\n\n");
  }
  if (typeof result?.content === "string") return result.content;
  if (Array.isArray(result?.content)) return extractText({ content: result.content });
  if (result != null) return compactJson(result);
  return toolText(value);
}

export function toolResultPart(value, parent) {
  const result = parent?.toolUseResult ?? parent?.tool_use_result;
  const structuredDiff = unifiedDiffFromStructuredPatch(result);
  const text = structuredDiff ?? toolResultText(value, parent);
  if (!text.trim()) return [];
  const status = stringField(result, ["status"])
    ?? (value?.is_error === true || value?.isError === true ? "failed" : null)
    ?? (result?.interrupted === true ? "interrupted" : null);
  const exitCode = Number.isInteger(result?.exit_code)
    ? result.exit_code
    : Number.isInteger(result?.exitCode)
      ? result.exitCode
      : null;
  return [{
    role: "tool",
    kind: structuredDiff ? "file_change" : "tool",
    text,
    language: null,
    command: null,
    cwd: null,
    status,
    exit_code: exitCode,
    source_execution_id: sourceExecutionId(value),
    content_card: structuredDiff
      ? {
          schema_version: 1,
          kind: "claude-code.file-change",
          semantic_role: "file-change",
          renderer: "diff",
        }
      : {
          schema_version: 1,
          kind: "claude-code.result",
          semantic_role: "result",
          renderer: "terminal_output",
        },
    metadata_json: JSON.stringify(compactObject({
      type: structuredDiff ? "file-change" : "result",
      format: structuredDiff ? "diff" : "plain",
      status,
      exit_code: exitCode,
      ...compactToolMetadata(value),
      is_tool_result: true,
      source_type: structuredDiff ? "file_change" : undefined,
      execution_kind: structuredDiff ? "file_change" : undefined,
      file_path: stringField(result, ["filePath", "file_path", "path"]),
    })),
  }];
}

export function assistantMessageParts(payload, parent) {
  if (!Array.isArray(payload?.content)) {
    const text = extractText(payload);
    const part = text.trim() ? answerTextPart("assistant", text) : null;
    return part ? [part] : [];
  }

  const parts = [];
  for (const item of payload.content) {
    if (!item || typeof item !== "object") {
      const part = answerTextPart("assistant", item);
      if (part) parts.push(part);
      continue;
    }
    if (item.type === "tool_use") {
      parts.push(...toolUsePart(item, parent));
      continue;
    }
    if (item.type === "tool_result") {
      parts.push(...toolResultPart(item, parent));
      continue;
    }
    if (item.type === "reasoning" || item.type === "thinking") {
      const part = reasoningPart(item);
      if (part) parts.push(part);
      continue;
    }
    if (isIgnoredContentValue(item)) continue;
    const text = extractText(item);
    if (text.trim()) {
      const part = answerTextPart("assistant", text);
      if (part) parts.push(part);
    }
  }
  return parts;
}

export function toolPart(host, value) {
  const recordType = stringField(value, ["type"]) ?? "";
  const toolName = stringField(value, ["tool_name", "toolName", "name"]);
  const command = stringField(value?.tool_input, ["command"]) ?? stringField(value, ["command", "cmd"]);
  const text = toolText(value) || (toolName ? `${recordType || "tool"}: ${toolName}` : "");
  if (!command && !text.trim()) return [];
  const lowerName = (toolName ?? "").toLowerCase();
  const kind = lowerName.includes("patch") || lowerName.includes("edit") || recordType === "patch"
    ? "file_change"
    : command || recordType.includes("shell")
      ? "command"
      : "tool";
  const cwd = projectPathFromValue(value?.tool_input) ?? projectPathFromValue(value) ?? null;
  const status = stringField(value, ["status"]) ?? null;
  const exitCode = Number.isInteger(value?.exit_code) ? value.exit_code : null;
  if (kind === "command") {
    const parts = [];
    const executionId = sourceExecutionId(value)
      ?? (command?.trim() && text.trim()
        ? `inline-${host.sha256(JSON.stringify(value)).slice(0, 24)}`
        : null);
    if (command?.trim()) {
      parts.push({
        role: "tool",
        kind: "command",
        text: null,
        language: null,
        command,
        cwd,
        status: null,
        exit_code: null,
        source_execution_id: executionId,
        content_card: {
          schema_version: 1,
          kind: "claude-code.command",
          semantic_role: "command",
          renderer: "command",
        },
        metadata_json: JSON.stringify(compactObject({ type: "command", cwd, ...compactToolMetadata(value) })),
      });
    }
    if (text.trim()) {
      parts.push({
        role: "tool",
        kind: "tool",
        text,
        language: null,
        command: null,
        cwd: null,
        status,
        exit_code: exitCode,
        source_execution_id: executionId,
        content_card: {
          schema_version: 1,
          kind: "claude-code.result",
          semantic_role: "result",
          renderer: "terminal_output",
        },
        metadata_json: JSON.stringify(compactObject({
          type: "result",
          format: "plain",
          status,
          exit_code: exitCode,
          is_tool_result: true,
          ...compactToolMetadata(value),
        })),
      });
    }
    return parts;
  }
  return [{
    role: "tool",
    kind,
    text: text.trim() ? text : null,
    language: null,
    command: null,
    cwd,
    status,
    exit_code: exitCode,
    content_card: kind === "file_change"
      ? {
          schema_version: 1,
          kind: "claude-code.file-change",
          semantic_role: "file-change",
          renderer: "diff",
        }
      : {
          schema_version: 1,
          kind: "claude-code.result",
          semantic_role: "result",
          renderer: "terminal_output",
        },
    metadata_json: JSON.stringify(compactObject({ type: "result", format: "plain", ...compactToolMetadata(value) })),
  }];
}
