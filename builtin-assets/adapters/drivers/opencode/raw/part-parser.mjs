/**
 * @file OpenCode raw part parsing, summary diff normalization, and protocol helpers.
 * Zero node:* imports, zero Buffer / process.env dependencies.
 */
import { subagentAnchorPart, summarizeReport } from "../domain/subagents.mjs";
import { buildProtocolFramePart, wireFlagTrue } from "../domain/omo-routing.mjs";

export const DEFAULT_PATCH_BUDGET_BYTES = 16 * 1024 * 1024;
export const IGNORED_PART_TYPES = [
  "reasoning",
  "step-start",
  "step-finish",
  "step_finish",
  "compaction",
  "retry",
  "snapshot",
];

// Tool names whose raw `input` is handed to shared `cleaning` Pass 05 for ambient compaction
// (and stripped by Pass 05 immediately after formatting). Non-ambient tools never attach raw input.
const AMBIENT_TOOL_NAMES = new Set([
  "read", "view", "read_file", "view_file",
  "view_file_outline", "read_file_outline",
  "ls", "list", "listdir", "list_dir", "list_directory", "read_dir",
  "webfetch", "web_fetch", "fetch_web_page", "read_url_content", "read_resource",
  "grep", "grep_search", "search", "find_in_files",
  "glob", "find", "find_files", "find_by_name", "file_search", "locate_files",
  "websearch", "web_search", "search_web", "search_docs",
]);

export function utf8ByteLength(text) {
  const str = String(text ?? "");
  let bytes = 0;
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    if (code < 0x80) {
      bytes += 1;
    } else if (code < 0x800) {
      bytes += 2;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      i += 1;
      bytes += 4;
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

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

export function parseJson(text) {
  if (!text) return null;
  if (typeof text === "object") return text;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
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

export function metadataJson(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

export function valueText(value, keys) {
  for (const key of keys) {
    const candidate = value?.[key];
    if (typeof candidate === "string") return candidate;
    if (typeof candidate === "number") return String(candidate);
  }
  return null;
}

export function nestedValue(value, path) {
  let current = value;
  for (const key of path) {
    if (!current || typeof current !== "object") return null;
    current = current[key];
  }
  return current ?? null;
}

export function nestedText(value, paths) {
  for (const path of paths) {
    const candidate = nestedValue(value, path);
    if (typeof candidate === "string") return candidate;
    if (typeof candidate === "number") return String(candidate);
  }
  return null;
}

export function nestedInteger(value, paths) {
  for (const path of paths) {
    const candidate = nestedValue(value, path);
    if (Number.isInteger(candidate)) return candidate;
  }
  return null;
}

function parseMetadataObj(value) {
  if (!value) return {};
  if (typeof value === "object" && !Array.isArray(value)) return { ...value };
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? { ...parsed } : {};
  } catch {
    return {};
  }
}

export function resolvePatchBudgetBytes(sourceConfig = null) {
  const configured = Number(sourceConfig?.patch_budget_bytes);
  return Number.isFinite(configured) && configured > 0 ? Math.trunc(configured) : DEFAULT_PATCH_BUDGET_BYTES;
}

export function canonicalSummaryDiff(entries, patchBudgetBytes = DEFAULT_PATCH_BUDGET_BYTES) {
  if (!Array.isArray(entries)) return null;
  const validEntries = [];
  let totalBytes = 0;

  for (const entry of entries) {
    if (!entry || typeof entry !== "object" || typeof entry.patch !== "string" || !entry.patch.trim()) continue;
    const filePath = String(entry.file ?? entry.path ?? "").replace(/^[./\\]+/, "").replaceAll("\\", "/");
    if (!filePath) continue;
    let patch = entry.patch.replace(/\r\n?/g, "\n").trim();
    patch = patch.replace(/^Index:[^\n]*\n=+\n(?:---[^\n]*\n\+\+\+[^\n]*\n)?/, "").trim();
    if (!patch) continue;
    totalBytes += utf8ByteLength(patch);
    validEntries.push({ filePath, patch, status: entry.status });
  }

  if (validEntries.length === 0) return null;

  const budget = Number.isFinite(patchBudgetBytes) && patchBudgetBytes > 0
    ? patchBudgetBytes
    : DEFAULT_PATCH_BUDGET_BYTES;
  if (totalBytes > budget) {
    return {
      reduced: true,
      fileCount: validEntries.length,
      originalBytes: totalBytes,
      filePaths: validEntries.map((e) => e.filePath),
    };
  }

  const files = [];
  for (const { filePath, patch, status: rawStatus } of validEntries) {
    if (patch.startsWith("diff --git ")) {
      files.push(patch);
      continue;
    }
    const status = String(rawStatus ?? "modified").toLowerCase();
    const oldPath = status === "added" || status === "new" ? "/dev/null" : `a/${filePath}`;
    const newPath = status === "deleted" || status === "removed" ? "/dev/null" : `b/${filePath}`;
    files.push([
      `diff --git a/${filePath} b/${filePath}`,
      `--- ${oldPath}`,
      `+++ ${newPath}`,
      patch,
    ].join("\n"));
  }
  return {
    reduced: false,
    text: files.join("\n"),
  };
}

export function applySummaryDiffResult(part, result, warnFn = null) {
  if (!part || !result) return false;
  if (result.reduced) {
    part.text = [
      "# File changes reduced: patch payload exceeded safety budget",
      `# Total files changed: ${result.fileCount}`,
      `# Total original patch size: ${result.originalBytes} bytes`,
      "# Retained representation: available file paths and summary statistics",
      "",
      "Files:",
      ...result.filePaths.map((p) => `- ${p}`),
      "",
      "[Content truncated]",
    ].join("\n");
    const meta = parseMetadataObj(part.metadata_json);
    meta.truncated = true;
    meta.content_reduced = true;
    meta.original_file_count = result.fileCount;
    meta.original_bytes = result.originalBytes;
    meta.retained_representation = "file_paths_and_statistics";
    meta.truncation_reason = "patch_payload_exceeded_safety_budget";
    part.metadata_json = JSON.stringify(meta);

    if (typeof warnFn === "function") {
      warnFn(
        `OpenCode summary diff content reduced (${result.fileCount} files, ${result.originalBytes} bytes): exceeded safety budget`,
      );
    }
    return true;
  }

  part.text = result.text;
  return true;
}

export function attachSummaryDiff(parts, summaryDiffs, options = {}) {
  const result = canonicalSummaryDiff(summaryDiffs, options.patchBudgetBytes);
  if (!result) return false;
  const target = parts.find((part) => part?.kind === "file_change" && !part.text);
  if (!target) return false;
  return applySummaryDiffResult(target, result, options.warnFn);
}

function textPart(role, text) {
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
    metadata_json: role === "assistant" ? metadataJson({ type: "answer", format: "markdown" }) : null,
  };
}

function extractContentBlocksText(raw) {
  let items = raw;
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!trimmed.startsWith("[")) return raw;
    const parsed = parseJson(trimmed);
    if (!Array.isArray(parsed)) return raw;
    items = parsed;
  }
  if (!Array.isArray(items)) return null;
  const lines = [];
  for (const item of items) {
    if (typeof item === "string") {
      if (item.trim()) lines.push(item);
    } else if (item && typeof item === "object") {
      const piece = valueText(item, ["text", "content", "output", "message"]);
      if (typeof piece === "string" && piece.trim()) lines.push(piece);
    }
  }
  return lines.join("\n");
}

export function partText(kind, value, fallback) {
  if (fallback != null && String(fallback) !== "") {
    const extracted = extractContentBlocksText(fallback);
    if (extracted !== null) return extracted;
    return String(fallback);
  }
  if (!value) return "";
  const contentBlocks = extractContentBlocksText(nestedValue(value, ["state", "content"]));
  if (contentBlocks) return contentBlocks;
  return valueText(value, ["text", "content", "output", "message"])
    ?? nestedText(value, [["state", "output"], ["state", "metadata", "output"], ["state", "error", "message"], ["error", "message"]])
    ?? "";
}

export function normalizePart(row, role, options = {}) {
  const rawData = parseJson(row.data);
  const rawToolInput = parseJson(row.tool_input);
  const data = rawData ?? compactObject({
    type: row.kind,
    kind: row.kind,
    command: row.command,
    cmd: row.command,
    cwd: row.cwd,
    directory: row.cwd,
    status: row.status,
    exit_code: integerValue(row.exit_code),
    tool: row.tool,
    title: row.title,
    description: row.description,
    ...(rawToolInput && typeof rawToolInput === "object" ? { input: rawToolInput } : {}),
  });
  const kind = row.kind ?? valueText(data, ["type", "kind"]) ?? "text";
  const text = partText(kind, data, row.text);
  const editDiffs = parseJson(row.edit_diffs);
  const editDiffResult = Array.isArray(editDiffs) && editDiffs.length > 0
    ? canonicalSummaryDiff(editDiffs, options.patchBudgetBytes)
    : null;
  if (!text && !editDiffResult && (!data || Object.keys(data).length === 0)) return null;
  if (IGNORED_PART_TYPES.includes(kind)) return null;

  const lowerRole = String(role || "").toLowerCase();
  if (wireFlagTrue(row.ignored) || wireFlagTrue(data?.ignored)) return [];
  if (wireFlagTrue(row.synthetic) || wireFlagTrue(data?.synthetic)) {
    if (lowerRole !== "user") {
      const syntheticText = String(text ?? "").trim();
      if (!syntheticText) return [];
      return [buildProtocolFramePart({
        adapterPrefix: "opencode",
        tag: "synthetic",
        plane: "agent_tool",
        text: syntheticText,
        metadata: { synthetic: true, source: "wire" },
      })];
    }
  }

  const toolName = String(row.tool ?? valueText(data, ["tool", "tool_name", "toolName", "name"]) ?? "").trim().toLowerCase();
  const declaredType = String(valueText(data, ["type", "kind"]) ?? kind).trim().toLowerCase();

  if (kind !== "text" && (toolName === "task" || ["subtask", "agent"].includes(declaredType))) {
    const prompt = row.subagent_prompt?.trim()
      || valueText(data, ["prompt"])?.trim()
      || null;
    const title = row.description?.trim()
      || row.title?.trim()
      || valueText(data, ["description", "title"])?.trim()
      || sanitizeSessionShortTitle(prompt)
      || null;
    const agentRole = row.subagent_type?.trim()
      || valueText(data, ["subagent_type", "subagentType", "agentType", "role"])?.trim()
      || null;
    const childExternalId = row.child_session_id?.trim()
      || valueText(data, ["sessionId", "session_id", "sessionID", "childSessionId", "child_session_id"])?.trim()
      || null;
    const rawStatus = String(
      valueText(data, ["status"]) ?? nestedText(data, [["state", "status"]]) ?? "",
    ).trim().toLowerCase();
    const status = /^(error|failed|failure|cancelled|canceled|interrupted)$/.test(rawStatus)
      ? "failed"
      : rawStatus === "running" || rawStatus === "pending"
        ? rawStatus
        : "completed";
    const spawnAnchor = typeof row.source_execution_id === "string" && row.source_execution_id.trim()
      ? row.source_execution_id.trim()
      : typeof row.id === "string" && row.id.trim()
        ? row.id.trim()
        : null;
    return [subagentAnchorPart({
      childExternalId,
      spawnAnchor,
      agentRole,
      title,
      status,
      summary: summarizeReport(text),
    })];
  }

  const normalizedKind = kind === "tool"
    ? "tool"
    : kind === "command"
      ? "command"
      : kind === "patch" || kind === "file"
        ? "file_change"
        : kind === "subtask" || kind === "agent"
          ? "subagent"
          : "text";
  const command = valueText(data, ["command", "cmd"])
    ?? nestedText(data, [["state", "input", "command"], ["input", "command"]])
    ?? null;
  const normalizedRole = lowerRole === "user"
    ? "user"
    : normalizedKind === "tool" || normalizedKind === "command"
      ? "tool"
      : "assistant";
  if (normalizedKind === "text") {
    const part = textPart(normalizedRole, text);
    return part ? [part] : [];
  }

  const cwd = valueText(data, ["cwd", "directory", "workdir"])
    ?? nestedText(data, [["state", "input", "workdir"], ["state", "input", "cwd"], ["input", "workdir"], ["input", "cwd"]])
    ?? null;
  const status = valueText(data, ["status"])
    ?? nestedText(data, [["state", "status"]])
    ?? null;
  const exitCode = Number.isInteger(data?.exit_code)
    ? data.exit_code
    : nestedInteger(data, [["state", "metadata", "exit"], ["state", "exit"]]);
  const sourceExecutionId = typeof row.source_execution_id === "string" && row.source_execution_id.trim()
    ? row.source_execution_id.trim()
    : null;
  const rawStatus = String(status ?? "").trim().toLowerCase();
  const isFailed = /^(error|failed|failure|cancelled|canceled|interrupted|timeout|timed_out)$/.test(rawStatus)
    || (typeof exitCode === "number" && exitCode !== 0);

  if (editDiffResult && !isFailed) {
    const filePart = {
      role: "assistant",
      kind: "file_change",
      text: null,
      language: null,
      command: null,
      cwd,
      status,
      exit_code: exitCode,
      source_execution_id: sourceExecutionId,
      metadata_json: metadataJson({ type: "result", format: "plain" }, smallMetadata(data)),
    };
    applySummaryDiffResult(filePart, editDiffResult, options.warnFn);
    return [filePart];
  }

  const resultText = String(text ?? "").trim();
  const rawLabel = valueText(data, ["title", "description", "tool", "name"]);
  const commandLabel = rawLabel?.trim() || null;
  if (normalizedKind === "command" || command) {
    const parts = [];
    if (command?.trim()) {
      parts.push({
        role: normalizedRole,
        kind: "command",
        text: null,
        language: null,
        command,
        cwd,
        status: null,
        exit_code: null,
        source_execution_id: sourceExecutionId,
        command_label: commandLabel,
        metadata_json: metadataJson(
          { type: "command" },
          compactObject({ type: "command", cwd, command_label: commandLabel, ...smallMetadata(data) }),
        ),
      });
    }
    if (resultText) {
      parts.push({
        role: "tool",
        kind: "tool",
        text: resultText,
        language: null,
        command: null,
        cwd: null,
        status,
        exit_code: exitCode,
        source_execution_id: sourceExecutionId,
        metadata_json: metadataJson(
          { type: "result", format: "plain" },
          compactObject({ type: "result", format: "plain", status, exit_code: exitCode, ...smallMetadata(data) }),
        ),
      });
    }
    return parts;
  }

  const rawToolName = row.tool ?? valueText(data, ["tool", "tool_name", "toolName", "name"]);
  const toolInput = nestedValue(data, ["state", "input"])
    ?? nestedValue(data, ["input"])
    ?? nestedValue(data, ["tool_input"])
    ?? null;
  const attachAmbientInput = normalizedKind === "tool"
    && !isFailed
    && rawToolName
    && AMBIENT_TOOL_NAMES.has(String(rawToolName).trim().toLowerCase())
    && toolInput
    && typeof toolInput === "object"
    && !Array.isArray(toolInput);

  const contentCard = normalizedKind === "tool" || normalizedKind === "file_change" || normalizedKind === "subagent"
    ? { type: "result", format: "plain" }
    : { type: "answer", format: "markdown" };
  return [{
    role: normalizedRole,
    kind: normalizedKind,
    text: text || null,
    language: null,
    command: null,
    cwd,
    status,
    exit_code: exitCode,
    source_execution_id: sourceExecutionId,
    ...(rawToolName ? { tool_name: rawToolName } : {}),
    metadata_json: metadataJson(
      contentCard,
      compactObject({
        ...smallMetadata(data),
        ...(rawToolName ? { tool_name: rawToolName } : {}),
        ...(attachAmbientInput ? { tool_input: toolInput } : {}),
      }),
    ),
  }];
}

export function quoteIdent(name) {
  return `"${String(name).replace(/"/g, "\"\"")}"`;
}

export function pick(columns, candidates) {
  return candidates.find((candidate) => columns.includes(candidate)) ?? null;
}

export function jsonExtract(column, pathExpr) {
  const safePath = `'${String(pathExpr).replace(/'/g, "''")}'`;
  return `CASE WHEN ${quoteIdent(column)} IS NOT NULL AND json_valid(${quoteIdent(column)}) THEN json_extract(${quoteIdent(column)}, ${safePath}) ELSE NULL END`;
}

export function sqlCoalesce(expressions) {
  if (!expressions.length) return "NULL";
  return expressions.length === 1 ? expressions[0] : `COALESCE(${expressions.join(", ")})`;
}

export function messageKey(sessionId, messageId) {
  return `${sessionId}\u0000${messageId}`;
}

export function turnsForSession(turnsBySession, sessionId) {
  const existing = turnsBySession.get(sessionId);
  if (existing) return existing;
  const turns = [];
  turnsBySession.set(sessionId, turns);
  return turns;
}
