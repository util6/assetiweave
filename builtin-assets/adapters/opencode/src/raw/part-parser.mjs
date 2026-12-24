import {
  compactObject,
  integerValue,
  metadata,
  parseJson,
  sanitizeSessionShortTitle,
  smallMetadata,
} from "../lib/protocol.mjs";
import { textPart } from "../domain/content-cards.mjs";
import { applySummaryDiffResult, canonicalSummaryDiff } from "../domain/summary-diff.mjs";
import { subagentAnchorPart, summarizeReport } from "../domain/subagents.mjs";
import { formatAmbientToolAction } from "../../payload-policy.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";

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

export function normalizePart(row, role) {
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
    ? canonicalSummaryDiff(editDiffs)
    : null;
  if (!text && !editDiffResult && (!data || Object.keys(data).length === 0)) return null;
  if (["reasoning", "step-start", "step-finish", "step_finish", "compaction", "retry", "snapshot"].includes(kind)) return null;
  const lowerRole = String(role || "").toLowerCase();
  const ignoredFlag = row.ignored === 1 || row.ignored === true || row.ignored === "1"
    || data?.ignored === true || data?.ignored === 1;
  if (ignoredFlag) return [];
  const syntheticFlag = row.synthetic === 1 || row.synthetic === true || row.synthetic === "1"
    || data?.synthetic === true || data?.synthetic === 1;
  if (syntheticFlag && lowerRole !== "user") {
    const syntheticText = String(text ?? "").trim();
    if (!syntheticText) return [];
    return [buildAbsorbedProtocolPart({
      adapterPrefix: "opencode",
      tag: "synthetic",
      plane: "agent_tool",
      text: syntheticText,
      metadata: { synthetic: true, source: "wire" },
    })];
  }
  const toolName = String(row.tool ?? valueText(data, ["tool", "tool_name", "toolName", "name"]) ?? "").trim().toLowerCase();
  const declaredType = String(valueText(data, ["type", "kind"]) ?? kind).trim().toLowerCase();
  // OpenCode 的 `task` 工具调用就是子代理派发步：这一步原位产出轻量锚点，
  // 不落普通 tool Part，也不带 content_card（后端映射成 opencode.subagent）。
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
      metadata_json: metadata({ type: "result", format: "plain" }, smallMetadata(data)),
    };
    applySummaryDiffResult(filePart, editDiffResult);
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
        metadata_json: metadata(compactObject({ type: "command", cwd, command_label: commandLabel }), smallMetadata(data)),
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
        metadata_json: metadata(
          compactObject({ type: "result", format: "plain", status, exit_code: exitCode }),
          smallMetadata(data),
        ),
      });
    }
    return parts;
  }
  const rawToolName = row.tool ?? valueText(data, ["tool", "tool_name", "toolName", "name"]);
  if (normalizedKind === "tool" && !isFailed && rawToolName) {
    const toolInput = nestedValue(data, ["state", "input"])
      ?? nestedValue(data, ["input"])
      ?? nestedValue(data, ["tool_input"])
      ?? data;
    const ambient = formatAmbientToolAction(rawToolName, toolInput, cwd);
    if (ambient) {
      return [{
        role: "tool",
        kind: "tool",
        tool_name: rawToolName,
        text: ambient.line,
        language: null,
        command: null,
        cwd: null,
        status: null,
        exit_code: null,
        source_execution_id: sourceExecutionId,
        content_card: {
          schema_version: 1,
          kind: "opencode.ambient",
          semantic_role: "ambient",
          renderer: "compact_action",
        },
        metadata_json: JSON.stringify(compactObject({
          ...smallMetadata(data),
          type: "ambient",
          format: "plain",
          signal: "ambient",
          execution_kind: ambient.executionKind,
          tool_name: rawToolName,
          file_path: ambient.filePath,
          line_start: ambient.lineStart,
          line_end: ambient.lineEnd,
        })),
      }];
    }
  }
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
    metadata_json: metadata(contentCard, smallMetadata(data)),
  }];
}
