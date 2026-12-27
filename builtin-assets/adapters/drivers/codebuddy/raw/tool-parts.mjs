/**
 * @file Raw CodeBuddy tool allowlist, Write/Edit unified diffs, and Bash output extraction.
 * Emits `metadata.tool_input` for ambient-candidate tools so shared `cleaning/` Pass 05
 * performs ambient compaction and failure isolation.
 */
import { ADAPTER_ID, compactObject } from "./message-extractors.mjs";

export const READ_TOOLS = ["Read", "LS", "List", "WebFetch", "present_files", "show_widget", "widget_guidelines"];
export const SEARCH_TOOLS = ["Grep", "Glob", "WebSearch"];
const AMBIENT_EXCLUDED = new Set(["bash", "present_files", "show_widget", "widget_guidelines"]);

const SUPPORTED_CODEBUDDY_TOOLS = new Set([
  "bash",
  "write",
  "edit",
  "multiedit",
  "notebookedit",
  "read",
  "grep",
  "glob",
  "webfetch",
  "websearch",
  "ls",
  "list",
  "todowrite",
  "updateplan",
  "agent",
  "present_files",
  "show_widget",
  "widget_guidelines",
]);

export function isSupportedCodebuddyTool(toolName) {
  return SUPPORTED_CODEBUDDY_TOOLS.has(String(toolName ?? "").trim().toLowerCase());
}

export function resolveFilePathArg(args) {
  if (!args || typeof args !== "object") return null;
  for (const key of ["path", "file_path", "filePath"]) {
    if (typeof args[key] === "string" && args[key].trim()) return args[key].trim();
  }
  return null;
}

function executionKindForTool(toolName) {
  const lower = String(toolName ?? "").trim().toLowerCase();
  if (READ_TOOLS.some((t) => t.toLowerCase() === lower)) return "read";
  if (SEARCH_TOOLS.some((t) => t.toLowerCase() === lower)) return "search";
  return null;
}

function createUnifiedNewFileDiff(targetPath, content) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const lines = String(content ?? "").replace(/\r\n/g, "\n").split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ b/${norm}`,
    `@@ -0,0 +1,${lines.length} @@`,
    ...lines.map((l) => `+${l}`),
  ].join("\n");
}

function createUnifiedReplaceDiff(targetPath, oldStr, newStr) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const oldLines = String(oldStr ?? "").replace(/\r\n/g, "\n").split("\n");
  const newLines = String(newStr ?? "").replace(/\r\n/g, "\n").split("\n");
  if (oldLines.length > 0 && oldLines[oldLines.length - 1] === "") oldLines.pop();
  if (newLines.length > 0 && newLines[newLines.length - 1] === "") newLines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    `--- a/${norm}`,
    `+++ b/${norm}`,
    `@@ -1,${oldLines.length} +1,${newLines.length} @@`,
    ...oldLines.map((l) => `-${l}`),
    ...newLines.map((l) => `+${l}`),
  ].join("\n");
}

export function extractBashOutput(text) {
  const stdoutM = text.match(/Stdout:\s*([\s\S]*?)(?:\nStderr:|$)/i);
  const stderrM = text.match(/Stderr:\s*([\s\S]*?)(?:\nExit Code:|$)/i);
  const out = (stdoutM ? stdoutM[1].trim() : "").replace(/^\(empty\)$/, "");
  const err = (stderrM ? stderrM[1].trim() : "").replace(/^\(empty\)$/, "");
  if (out && err) return `${out}\n${err}`;
  if (out) return out;
  if (err) return err;
  return text.replace(/^Command:.*?\n/i, "").replace(/Exit Code:.*$/i, "").trim();
}

export function buildWriteFileChangePart({ toolName, callId, args, cwd }) {
  const targetPath = resolveFilePathArg(args);
  return {
    role: "tool",
    kind: "file_change",
    text: createUnifiedNewFileDiff(targetPath, args.content),
    language: null,
    command: null,
    cwd: cwd || null,
    status: "success",
    exit_code: 0,
    source_execution_id: callId,
    metadata_json: JSON.stringify({ tool_name: toolName, execution_kind: "file_change", file_path: targetPath }),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.file-change`,
      semantic_role: "file-change",
      renderer: "diff",
    },
  };
}

export function buildEditFileChangePart({ toolName, callId, args, cwd }) {
  const targetPath = resolveFilePathArg(args);
  return {
    role: "tool",
    kind: "file_change",
    text: createUnifiedReplaceDiff(targetPath, args.old_string, args.new_string),
    language: null,
    command: null,
    cwd: cwd || null,
    status: "success",
    exit_code: 0,
    source_execution_id: callId,
    metadata_json: JSON.stringify({ tool_name: toolName, execution_kind: "file_change", file_path: targetPath }),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.file-change`,
      semantic_role: "file-change",
      renderer: "diff",
    },
  };
}

export function buildToolCallPart({ toolName, callId, args, cwd }) {
  const executionKind = executionKindForTool(toolName);
  const signal = executionKind ? "ambient" : undefined;
  const lower = String(toolName ?? "").trim().toLowerCase();
  const passToolInput = Boolean(
    executionKind
    && !AMBIENT_EXCLUDED.has(lower)
    && args
    && typeof args === "object"
    && !Array.isArray(args),
  );

  let command = null;
  let desc = null;
  let kind = "tool";
  let commandLabel = null;
  if (toolName === "Bash" && args?.command) {
    kind = "command";
    command = args.command;
    desc = args.description || args.command;
    const rawDesc = typeof args.description === "string" ? args.description.trim() : null;
    commandLabel = rawDesc || null;
  } else {
    desc = typeof args === "object" ? JSON.stringify(args) : String(args || "");
    const rawDesc = typeof args?.description === "string"
      ? args.description.trim()
      : (typeof args?.subagent_type === "string" ? args.subagent_type.trim() : null);
    commandLabel = rawDesc || null;
  }

  return {
    role: "tool",
    kind,
    tool_name: toolName || undefined,
    text: desc,
    language: null,
    command,
    cwd: cwd || null,
    status: null,
    exit_code: null,
    source_execution_id: callId,
    command_label: commandLabel,
    metadata_json: JSON.stringify(compactObject({
      tool_name: toolName,
      execution_kind: executionKind,
      signal,
      file_path: resolveFilePathArg(args) ?? undefined,
      command_label: commandLabel,
      ...(passToolInput ? { tool_input: args } : {}),
    })),
    content_card: {
      schema_version: 1,
      kind: kind === "command" ? `${ADAPTER_ID}.command` : `${ADAPTER_ID}.tool`,
      renderer: kind === "command" ? "command" : "plain",
    },
  };
}

export function buildToolResultPart({ matchedTool, matchedCall, callId, entry, outputText }) {
  let resolvedOutput = outputText;
  let status = entry.status === "failed" ? "failed" : "success";
  let exitCode = entry.providerData?.toolResult?.rawResponse?.exitCode;

  const executionKind = executionKindForTool(matchedTool);
  const signal = executionKind ? "ambient" : undefined;

  if (matchedTool === "Bash") {
    if (exitCode == null) {
      const m = resolvedOutput.match(/Exit Code:\s*(\d+)/i);
      if (m) exitCode = parseInt(m[1], 10);
    }
    if (exitCode == null) exitCode = status === "failed" ? 1 : 0;
    status = exitCode === 0 ? "success" : "failed";
    resolvedOutput = extractBashOutput(resolvedOutput);
  }

  return {
    role: "tool",
    kind: "tool",
    text: resolvedOutput,
    language: null,
    command: null,
    cwd: entry.cwd || null,
    status,
    exit_code: exitCode,
    source_execution_id: callId,
    metadata_json: JSON.stringify(compactObject({
      status,
      exit_code: exitCode,
      execution_kind: executionKind,
      signal,
      is_tool_result: true,
      file_path: resolveFilePathArg(matchedCall?.args) ?? undefined,
      tool_name: matchedTool,
    })),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.result`,
      renderer: matchedTool === "Bash" ? "terminal_output" : "plain",
    },
  };
}
