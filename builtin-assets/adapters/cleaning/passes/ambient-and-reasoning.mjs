/**
 * @file Pass 05: Structured ambient tool action formatting, shell ambient compaction,
 * adjacent ambient batching, and adjacent pure reasoning merging.
 */
import {
  PAYLOAD_POLICY_VERSION,
  cleanText,
  compactObject,
  executionIdOf,
  integer,
  isCommandPart,
  isFailure,
  isResultPart,
  normalizePath,
  parseMetadata,
} from "../shared/meta-and-diff.mjs";
import { isAmbientPart, isFileChangePart, isSkillPart } from "../shared/part-predicates.mjs";
import { compactAdjacentReasoningParts } from "../shared/reasoning-compactor.mjs";
import {
  formatAmbientShellCommand,
  formatReadTargetWithRange,
  isSkillFileTarget,
} from "../shared/shell-ambient.mjs";

export { compactAdjacentReasoningParts };

const TOOL_READ_SET = new Set(["read", "view", "read_file", "view_file"]);
const TOOL_OUTLINE_SET = new Set(["view_file_outline", "read_file_outline"]);
const TOOL_LIST_SET = new Set(["ls", "list", "listdir", "list_dir", "list_directory", "read_dir"]);
const TOOL_FETCH_SET = new Set(["webfetch", "web_fetch", "fetch_web_page", "read_url_content", "read_resource"]);
const TOOL_SEARCH_SET = new Set(["grep", "grep_search", "search", "find_in_files"]);
const TOOL_FIND_SET = new Set(["glob", "find", "find_files", "find_by_name", "file_search", "locate_files"]);
const TOOL_WEB_SEARCH_SET = new Set(["websearch", "web_search", "search_web", "search_docs"]);

function positiveLineInt(value) {
  const num = integer(value);
  return num != null && num > 0 ? num : null;
}

function parseToolInputObj(input) {
  if (input && typeof input === "object" && !Array.isArray(input)) return input;
  if (typeof input === "string" && input.trimStart().startsWith("{")) {
    try {
      const parsed = JSON.parse(input);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed;
    } catch {
      return {};
    }
  }
  return {};
}

export function formatAmbientToolAction(toolName, rawInput, cwd = null) {
  const lower = cleanText(toolName).toLowerCase();
  if (!lower) return null;
  const input = parseToolInputObj(rawInput);
  if (input.isSkillFile === true || input.IsSkillFile === true || String(input.IsSkillFile ?? "").toLowerCase() === "true") {
    return null;
  }

  const rawPath = cleanText(
    input.file_path ?? input.filePath ?? input.path ?? input.AbsolutePath ??
    input.TargetFile ?? input.target_file ?? input.uri ?? "",
  );
  if (rawPath && isSkillFileTarget(rawPath)) return null;

  if (TOOL_READ_SET.has(lower)) {
    if (!rawPath) return null;
    const startLine = positiveLineInt(
      input.StartLine ?? input.startLine ?? input.start_line ?? input.line_start ?? input.offset,
    );
    const limit = positiveLineInt(input.limit ?? input.line_limit ?? input.lineLimit);
    const explicitEnd = positiveLineInt(
      input.EndLine ?? input.endLine ?? input.end_line ?? input.line_end,
    );
    const endLine = explicitEnd ?? (startLine != null && limit != null ? startLine + limit - 1 : null);
    const formatted = formatReadTargetWithRange(rawPath, cwd, startLine ?? (endLine ? 1 : null), endLine);
    if (!formatted) return null;
    return {
      line: `Read ${formatted}`,
      executionKind: "read",
      filePath: normalizePath(rawPath, cwd),
      lineStart: startLine,
      lineEnd: endLine,
      toolName,
    };
  }

  if (TOOL_OUTLINE_SET.has(lower)) {
    if (!rawPath) return null;
    const resolved = normalizePath(rawPath, cwd);
    return { line: `Outline ${resolved}`, executionKind: "read", filePath: resolved, toolName };
  }

  if (TOOL_LIST_SET.has(lower)) {
    const rawDir = cleanText(
      input.DirectoryPath ?? input.directory_path ?? input.directory ??
      input.path ?? input.filePath ?? input.file_path ?? cwd ?? "",
    );
    if (rawDir && isSkillFileTarget(rawDir)) return null;
    const resolved = rawDir ? normalizePath(rawDir, cwd) : ".";
    return { line: `List ${resolved}`, executionKind: "read", filePath: resolved, toolName };
  }

  if (TOOL_FETCH_SET.has(lower)) {
    const target = cleanText(input.url ?? input.Url ?? input.uri ?? input.Uri ?? rawPath);
    if (!target) return null;
    const verb = lower === "read_resource" ? "Read" : "Fetch";
    return { line: `${verb} ${target}`, executionKind: "read", filePath: target, toolName };
  }

  if (TOOL_SEARCH_SET.has(lower)) {
    const query = cleanText(input.pattern ?? input.Pattern ?? input.query ?? input.Query ?? input.regex ?? "");
    const scope = cleanText(
      input.SearchPath ?? input.SearchDirectory ?? input.directory ?? input.DirectoryPath ??
      input.path ?? input.filePath ?? input.file_path ?? "",
    );
    const normScope = scope ? normalizePath(scope, cwd) : null;
    if (!query && !normScope) return null;
    const shortQuery = query.length > 64 ? `${query.slice(0, 61)}...` : query;
    const line = shortQuery && normScope
      ? `Search "${shortQuery}" @ ${normScope}`
      : shortQuery
        ? `Search "${shortQuery}"`
        : `Search @ ${normScope}`;
    return { line, executionKind: "search", filePath: normScope, toolName };
  }

  if (TOOL_FIND_SET.has(lower)) {
    const pattern = cleanText(input.pattern ?? input.Pattern ?? input.glob ?? input.query ?? input.Query ?? "");
    const scope = cleanText(input.SearchDirectory ?? input.directory ?? input.DirectoryPath ?? input.path ?? "");
    const normScope = scope ? normalizePath(scope, cwd) : (cwd ? normalizePath(".", cwd) : null);
    if (!pattern && !normScope) return null;
    const line = pattern && normScope ? `Find ${pattern} @ ${normScope}` : `Find ${pattern || normScope}`;
    return { line, executionKind: "search", filePath: normScope, toolName };
  }

  if (TOOL_WEB_SEARCH_SET.has(lower)) {
    const query = cleanText(input.query ?? input.Query ?? input.search_query ?? input.q ?? "");
    if (!query) return null;
    const shortQuery = query.length > 64 ? `${query.slice(0, 61)}...` : query;
    return { line: `Search "${shortQuery}"`, executionKind: "search", filePath: null, toolName };
  }

  return null;
}

export function captureRawCommands(session) {
  const rawCommands = new WeakMap();
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (!part || typeof part !== "object" || !isCommandPart(part)) continue;
      const raw = cleanText(part.command) || cleanText(part.text);
      if (raw) rawCommands.set(part, raw);
    }
  }
  return rawCommands;
}

function extractAmbientFilePaths(part, metadata) {
  const paths = new Set();
  if (typeof metadata?.file_path === "string" && metadata.file_path.trim()) {
    paths.add(metadata.file_path.trim());
  }
  if (typeof metadata?.location?.file_path === "string" && metadata.location.file_path.trim()) {
    paths.add(metadata.location.file_path.trim());
  }
  const text = typeof part?.text === "string" ? part.text : "";
  for (const rawLine of text.split(/\r?\n/)) {
    const match = rawLine.trim().match(/^(?:Read|Outline|Symbol|List)\s+(.+?)(?:#L\d+(?:-\d+)?)?(?:\s+.*)?$/i);
    if (match?.[1]) {
      paths.add(match[1].trim());
    }
  }
  return paths;
}

function isUnmatchedAmbientResult(part, ambientBatch) {
  if (!part || !isResultPart(part) || !Array.isArray(ambientBatch) || ambientBatch.length === 0) {
    return false;
  }
  if (executionIdOf(part)) return false;
  const meta = parseMetadata(part.metadata_json);
  const execKind = String(meta.execution_kind || "").toLowerCase();
  if (execKind !== "read" && execKind !== "search" && execKind !== "list") {
    return false;
  }
  if (execKind === "search" || execKind === "list") {
    const prev = ambientBatch[ambientBatch.length - 1];
    const prevMeta = parseMetadata(prev?.metadata_json);
    const prevKind = String(prevMeta.execution_kind || "").toLowerCase();
    return prevKind === execKind || String(prev?.text || "").trim().startsWith(execKind === "search" ? "Search " : "List ");
  }
  const resultPath = typeof meta.file_path === "string" ? meta.file_path.trim()
    : typeof meta.location?.file_path === "string" ? meta.location.file_path.trim()
      : "";
  const prev = ambientBatch[ambientBatch.length - 1];
  const prevPaths = extractAmbientFilePaths(prev, parseMetadata(prev?.metadata_json));
  if (resultPath && prevPaths.size > 0) {
    return prevPaths.has(resultPath);
  }
  return meta.signal === "ambient";
}

function flushAmbientBatch(batch, out, adapterPrefix) {
  if (batch.length === 0) return;
  if (batch.length === 1) {
    out.push(batch[0]);
    batch.length = 0;
    return;
  }

  const first = batch[0];
  const lines = [];
  const toolNames = new Set();
  const executionKinds = new Set();

  for (const item of batch) {
    const rawLines = String(item?.text || "")
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    lines.push(...rawLines);
    const meta = parseMetadata(item?.metadata_json);
    if (typeof item?.tool_name === "string" && item.tool_name.trim()) toolNames.add(item.tool_name.trim());
    if (typeof meta.tool_name === "string" && meta.tool_name.trim()) toolNames.add(meta.tool_name.trim());
    if (Array.isArray(meta.tool_names)) {
      for (const name of meta.tool_names) {
        if (typeof name === "string" && name.trim()) toolNames.add(name.trim());
      }
    }
    if (typeof meta.execution_kind === "string" && meta.execution_kind.trim()) {
      executionKinds.add(meta.execution_kind.trim());
    }
    if (Array.isArray(meta.execution_kinds)) {
      for (const kind of meta.execution_kinds) {
        if (typeof kind === "string" && kind.trim()) executionKinds.add(kind.trim());
      }
    }
  }

  const prefix = adapterPrefix || String(first.content_card?.kind || "").split(".")[0] || "agent";
  const singleTool = toolNames.size === 1 ? [...toolNames][0] : "ambient_batch";
  const mergedMeta = compactObject({
    type: "ambient",
    signal: "ambient",
    batch_count: lines.length,
    tool_names: [...toolNames],
    execution_kinds: [...executionKinds],
    payload_policy_version: PAYLOAD_POLICY_VERSION,
  });

  out.push({
    ...first,
    kind: "tool",
    tool_name: singleTool,
    command: null,
    text: lines.join("\n"),
    content_card: {
      schema_version: 1,
      kind: `${prefix}.ambient`,
      semantic_role: "ambient",
      renderer: "compact_action",
    },
    metadata_json: JSON.stringify(mergedMeta),
  });
  batch.length = 0;
}

export function compactAmbientActions(session, options = {}) {
  if (!session || !Array.isArray(session.turns)) return session;
  const { adapterPrefix = "", rawCommands = null } = options;

  for (const turn of session.turns) {
    const parts = Array.isArray(turn?.parts) ? turn.parts : [];
    if (parts.length === 0) continue;

    const failedExecIds = new Set();
    const ambientExecIds = new Set();

    for (const part of parts) {
      const execId = executionIdOf(part);
      if (execId && isFailure(part)) {
        failedExecIds.add(execId);
      }
    }

    const projected = [];
    for (let i = 0; i < parts.length; i += 1) {
      const part = parts[i];
      if (!part || typeof part !== "object") {
        projected.push(part);
        continue;
      }

      const execId = executionIdOf(part);
      const failed = isFailure(part) || Boolean(execId && failedExecIds.has(execId));

      if (isAmbientPart(part)) {
        if (!failed && execId) ambientExecIds.add(execId);
        projected.push(part);
        continue;
      }

      // Structured tool invocation emitted by pure RawSession drivers with metadata.tool_input.
      if (!failed && !isSkillPart(part) && !isFileChangePart(part)) {
        const meta = parseMetadata(part.metadata_json);
        const rawToolName = cleanText(part.tool_name || meta.tool_name || "");
        if (rawToolName && meta.tool_input && typeof meta.tool_input === "object" && !meta.is_tool_result) {
          const cwd = cleanText(part.cwd) || cleanText(meta.cwd) || null;
          const ambient = formatAmbientToolAction(rawToolName, meta.tool_input, cwd);
          if (ambient) {
            const prefix = adapterPrefix || String(part.content_card?.kind || "").split(".")[0] || "agent";
            const { tool_input: _droppedInput, ...restMeta } = meta;
            if (execId) ambientExecIds.add(execId);
            projected.push({
              ...part,
              kind: "tool",
              tool_name: rawToolName,
              command: null,
              text: ambient.line,
              content_card: {
                schema_version: 1,
                kind: `${prefix}.ambient`,
                semantic_role: "ambient",
                renderer: "compact_action",
              },
              metadata_json: JSON.stringify(compactObject({
                ...restMeta,
                type: "ambient",
                format: "plain",
                signal: "ambient",
                execution_kind: ambient.executionKind,
                tool_name: rawToolName,
                file_path: ambient.filePath,
                line_start: ambient.lineStart,
                line_end: ambient.lineEnd,
                payload_policy_version: PAYLOAD_POLICY_VERSION,
              })),
            });
            continue;
          }
        }
      }

      if (!failed && isCommandPart(part) && !isSkillPart(parts[i + 1])) {
        const meta = parseMetadata(part.metadata_json);
        const cwd = cleanText(part.cwd) || cleanText(meta.cwd) || null;
        const rawCmd = (rawCommands && typeof rawCommands.get === "function" ? rawCommands.get(part) : null)
          || cleanText(part.command)
          || cleanText(part.text);
        const converted = formatAmbientShellCommand(rawCmd, cwd, meta);
        if (converted) {
          const prefix = adapterPrefix || String(part.content_card?.kind || "").split(".")[0] || "agent";
          const toolNames = Array.isArray(converted.toolNames) && converted.toolNames.length > 0
            ? converted.toolNames
            : (converted.toolName ? [converted.toolName] : []);
          const executionKinds = Array.isArray(converted.executionKinds) && converted.executionKinds.length > 0
            ? converted.executionKinds
            : (converted.executionKind ? [converted.executionKind] : []);
          const resolvedToolName = cleanText(part.tool_name)
            || (toolNames.length === 1
              ? toolNames[0]
              : (converted.lineCount > 1 ? "ambient_batch" : converted.toolName));
          const nextMeta = compactObject({
            ...meta,
            type: "ambient",
            signal: "ambient",
            execution_kind: converted.executionKind,
            execution_kinds: executionKinds.length > 1 ? executionKinds : undefined,
            batch_count: converted.lineCount > 1 ? converted.lineCount : undefined,
            tool_name: resolvedToolName,
            tool_names: toolNames.length > 1 ? toolNames : undefined,
            file_path: converted.filePath,
            payload_policy_version: PAYLOAD_POLICY_VERSION,
          });
          if (execId) ambientExecIds.add(execId);
          projected.push({
            ...part,
            kind: "tool",
            tool_name: resolvedToolName,
            command: null,
            text: converted.line,
            content_card: {
              schema_version: 1,
              kind: `${prefix}.ambient`,
              semantic_role: "ambient",
              renderer: "compact_action",
            },
            metadata_json: JSON.stringify(nextMeta),
          });
          continue;
        }
      }

      projected.push(part);
    }

    const compacted = [];
    const ambientBatch = [];
    for (const part of projected) {
      const execId = executionIdOf(part);
      const failed = isFailure(part) || Boolean(execId && failedExecIds.has(execId));

      if (!failed && !isFileChangePart(part) && !isSkillPart(part) && isResultPart(part)) {
        if (execId && ambientExecIds.has(execId)) continue;
        if (isUnmatchedAmbientResult(part, ambientBatch)) continue;
        const isEmptyBody = !cleanText(part.text) && !cleanText(part.command);
        if (isEmptyBody && ambientBatch.length > 0) continue;
      }

      if (!failed && isAmbientPart(part)) {
        ambientBatch.push(part);
        continue;
      }

      flushAmbientBatch(ambientBatch, compacted, adapterPrefix);
      compacted.push(part);
    }
    flushAmbientBatch(ambientBatch, compacted, adapterPrefix);
    turn.parts = compactAdjacentReasoningParts(compacted);
  }

  return session;
}

export function run(sessions, ctx = {}) {
  const adapterPrefix = ctx.adapterPrefix || "agent";
  const rawCommands = ctx.rawCommands ?? null;
  for (const session of sessions) {
    compactAmbientActions(session, { adapterPrefix, rawCommands });
  }
  return sessions;
}

export const ambientAndReasoningPass = Object.freeze({
  id: "ambient-and-reasoning",
  after: Object.freeze(["execution-and-diff"]),
  run,
});
