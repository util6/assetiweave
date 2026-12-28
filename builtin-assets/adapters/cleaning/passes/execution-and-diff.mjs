/**
 * @file Pass 04: Execution classification, location extraction, command/result pairing,
 * canonical unified diff cleanup, and multi-file diff splitting.
 */
import {
  FAILURE_STATUS,
  SUCCESS_STATUSES,
  canonicalUnifiedDiff,
  cleanText,
  diagnosticText,
  executionIdOf,
  integer,
  isCommandPart,
  isFailure,
  isResultPart,
  isSuccessful,
  normalizePath,
  parseMetadata,
  splitFileChangeParts,
  writeMetadata,
} from "../shared/meta-and-diff.mjs";
import { formatAmbientShellCommand, isSkillFileTarget } from "../shared/shell-ambient.mjs";

const EXACT_READ_TOOLS = new Set([
  "view_file", "read_file", "read_url_content", "list_dir", "list_directory", "read_dir", "read_resource", "fetch_web_page",
]);
const EXACT_SEARCH_TOOLS = new Set([
  "grep_search", "search_web", "search_docs", "find_files", "file_search", "glob", "locate_files",
]);
const EXACT_FILE_CHANGE_TOOLS = new Set([
  "write_to_file", "write_file", "replace_file_content", "edit_file", "apply_patch", "create_file", "patch", "str_replace_editor", "code_action",
]);
const EXACT_PLAN_TOOLS = new Set(["update_plan", "todo_list", "task_plan"]);
const EXACT_SUBAGENT_TOOLS = new Set(["invoke_subagent", "subagent", "agent_task", "spawn_agent"]);

export function normalizeSessionPayload(session, options = {}) {
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    const originalParts = Array.isArray(turn?.parts) ? turn.parts : [];
    for (const part of originalParts) removePersistedShellProjection(part);
    const parts = originalParts;
    turn.parts = parts;
    const commands = new Map();
    const invocations = new Map();
    const results = new Map();

    for (const part of parts) {
      const executionId = executionIdOf(part);
      if (!executionId) continue;
      if (isCommandPart(part)) commands.set(executionId, part);
      if (!isResultPart(part)) invocations.set(executionId, part);
      else results.set(executionId, part);
    }

    const metaCache = new WeakMap();
    const getMeta = (part) => {
      if (!part || typeof part !== "object") return {};
      let cached = metaCache.get(part);
      if (!cached || cached.raw !== part.metadata_json) {
        cached = { raw: part.metadata_json, parsed: parseMetadata(part.metadata_json) };
        metaCache.set(part, cached);
      }
      return cached.parsed;
    };
    const updateMeta = (part, metadata) => {
      writeMetadata(part, metadata);
      if (part && typeof part === "object") {
        metaCache.set(part, { raw: part.metadata_json, parsed: metadata });
      }
    };

    for (const part of parts) {
      if (!part || typeof part !== "object" || !isCommandPart(part)) continue;
      const metadata = getMeta(part);
      const result = results.get(executionIdOf(part)) ?? null;
      const resultMetadata = result ? getMeta(result) : {};
      const executionKind = classifyExecution(part, metadata, result, resultMetadata);
      const outcome = inferOutcome(part, result, executionKind, metadata, resultMetadata);
      applyOutcome(part, outcome);

      if (executionKind === "read" || executionKind === "search") {
        const location = extractLocation(part.command ?? part.text, part.cwd, metadata);
        if (location) {
          part.command = formatLocation(location);
          part.text = null;
        }
        if (isSuccessful(part) || outcome.status === "completed") {
          metadata.signal = "ambient";
        }
        setExecutionMetadata(part, metadata, executionKind, location, updateMeta);
        continue;
      }
      if (executionKind === "unclassified") markUnclassified(part, metadata, updateMeta);
      else setExecutionMetadata(part, metadata, executionKind, null, updateMeta);
    }

    for (const part of parts) {
      if (!part || typeof part !== "object" || !isResultPart(part) || isCommandPart(part)) continue;
      const metadata = getMeta(part);
      const invocation = invocations.get(executionIdOf(part)) ?? null;
      const invocationMetadata = invocation ? getMeta(invocation) : {};
      const executionKind = classifyExecution(part, metadata, invocation, invocationMetadata);
      const outcome = inferOutcome(invocation, part, executionKind, invocationMetadata, metadata);
      applyOutcome(part, outcome);

      if (isFailure(part)) {
        part.text = diagnosticText(part, metadata);
        metadata.signal = "focus";
        setExecutionMetadata(part, metadata, executionKind, null, updateMeta);
      } else if (part.kind === "file_change" || executionKind === "file_change") {
        part.kind = "file_change";
        if (!metadata.content_reduced) {
          part.text = canonicalUnifiedDiff(part.text);
        }
        if (part.text) setFileChangeCard(part, metadata, updateMeta);
        else setEmptyFileChangeResultCard(part, metadata, updateMeta);
      } else if (
        executionKind === "read" ||
        executionKind === "search" ||
        ((executionKind !== "unclassified" || invocation != null) && isSuccessful(part))
      ) {
        part.text = null;
        clearPayloadBudgetMetadata(metadata);
        if (executionKind === "read" || executionKind === "search") {
          metadata.signal = "ambient";
        }
        setExecutionMetadata(part, metadata, executionKind, null, updateMeta);
      } else if (executionKind === "unclassified") {
        markUnclassified(part, metadata, updateMeta);
      } else {
        setExecutionMetadata(part, metadata, executionKind, null, updateMeta);
      }
    }

    const shouldFilterEmpty = options.pruneEmptyResults === true || parts.some((p) => {
      const card = p?.content_card;
      if (!card || typeof card !== "object") return false;
      if (typeof card.semantic_role === "string" && card.semantic_role.length > 0) return true;
      return typeof card.kind === "string" && card.kind.includes(".");
    });
    const splitParts = splitFileChangeParts(parts);
    turn.parts = shouldFilterEmpty ? splitParts.filter((part) => !isEmptyResultPayload(part, getMeta)) : splitParts;
  }
  return session;
}

function removePersistedShellProjection(part) {
  if (!part || typeof part !== "object") return;
  const rawMeta = part.metadata_json;
  if (typeof rawMeta === "string" && !rawMeta.includes("shell_execution_projection")) return;
  const metadata = parseMetadata(rawMeta);
  if (!("shell_execution_projection" in metadata)) return;
  delete metadata.shell_execution_projection;
  writeMetadata(part, metadata);
}

function classifyShellCommandKind(command, cwd, metadata) {
  if (!command) return null;
  const ambient = formatAmbientShellCommand(command, cwd, metadata);
  if (ambient) {
    if (
      ambient.toolName === "git" ||
      (Array.isArray(ambient.toolNames) && ambient.toolNames.includes("git"))
    ) {
      return null;
    }
    return ambient.executionKind === "search" ? "search" : "read";
  }
  if (isSkillFileTarget(command)) {
    const first = command.trim().split(/\s+/)[0]?.split(/[\\/]/).pop()?.toLowerCase() || "";
    if (/^(cat|head|tail|less|more|bat|nl|sed|awk)$/.test(first) && !/\s-(?:i\b|-in-place)/i.test(command)) {
      return "read";
    }
  }
  return null;
}

export function classifyExecution(part, metadata = {}, peer = null, peerMetadata = {}) {
  if (part && typeof part === "object" && !("metadata_json" in part) && !("command" in part && "role" in part)) {
    const opts = part;
    const toolName = String(opts.toolName ?? opts.tool_name ?? opts.name ?? "").toLowerCase().trim();
    const command = String(opts.command ?? "").trim();

    if (EXACT_READ_TOOLS.has(toolName)) return "read";
    if (EXACT_SEARCH_TOOLS.has(toolName)) return "search";
    if (EXACT_PLAN_TOOLS.has(toolName)) return "plan";
    if (EXACT_SUBAGENT_TOOLS.has(toolName)) return "subagent";
    if (EXACT_FILE_CHANGE_TOOLS.has(toolName)) return "file_change";

    const shellKind = classifyShellCommandKind(command, opts.cwd ?? null, opts.metadata ?? {});
    if (shellKind) return shellKind;
    if (command) return "shell";
    return "unclassified";
  }

  for (const candidate of [
    metadata.execution_kind,
    metadata.executionKind,
    peerMetadata?.execution_kind,
    peerMetadata?.executionKind,
  ]) {
    if (["read", "search", "shell", "file_change", "plan", "subagent"].includes(candidate)) {
      return candidate;
    }
  }

  const toolName = String(
    metadata.tool_name ?? metadata.toolName ?? metadata.name ?? metadata.tool ??
    peerMetadata?.tool_name ?? peerMetadata?.toolName ?? peerMetadata?.name ?? peerMetadata?.tool ?? "",
  ).toLowerCase().trim();

  if (EXACT_READ_TOOLS.has(toolName)) return "read";
  if (EXACT_SEARCH_TOOLS.has(toolName)) return "search";
  if (EXACT_PLAN_TOOLS.has(toolName)) return "plan";
  if (EXACT_SUBAGENT_TOOLS.has(toolName)) return "subagent";
  if (EXACT_FILE_CHANGE_TOOLS.has(toolName)) return "file_change";

  const sourceType = [
    metadata.source_type, metadata.sourceType, peerMetadata?.source_type, peerMetadata?.sourceType,
  ].filter(Boolean).join(" ").toLowerCase();
  const combinedIdent = `${toolName} ${sourceType}`.trim();

  if (/\b(?:view[_ -]?file|read[_ -]?file|read[_ -]?url|list[_ -]?directory|list[_ -]?dir|\bread\b|\bls\b)\b/.test(combinedIdent)) return "read";
  if (/\b(?:grep|search|find|glob)\b/.test(combinedIdent)) return "search";
  if (/\b(?:update[_ -]?plan|todo_list|task_plan)\b/.test(combinedIdent)) return "plan";
  if (/\b(?:invoke_subagent|subagent|agent_task|spawn_agent)\b/.test(combinedIdent)) return "subagent";
  if (/(?:^|\s)(?:apply[_ -]?patch|patch|edit|multi[_ -]?edit|write(?:[_ -]?file)?|create[_ -]?file|str[_ -]?replace[_ -]?editor|file[_ -]?change|code[_ -]?action)(?:\s|$)/.test(combinedIdent)) return "file_change";

  const command = String(part?.command ?? peer?.command ?? "").trim();
  const shellKind = classifyShellCommandKind(command, part?.cwd ?? peer?.cwd ?? null, metadata);
  if (shellKind) return shellKind;
  if (/shell|command|exec|run_command/.test(combinedIdent)) return "shell";
  if (part?.kind === "file_change" || peer?.kind === "file_change") return "file_change";
  if (isCommandPart(part) || isCommandPart(peer)) return "shell";
  return "unclassified";
}

function inferOutcome(command, result, executionKind, commandMetadata = {}, resultMetadata = {}) {
  const explicitExit = integer(result?.exit_code) ?? integer(command?.exit_code);
  const status = String(result?.status ?? command?.status ?? "").toLowerCase();
  const hasExplicitMetaError =
    resultMetadata?.is_error === true ||
    commandMetadata?.is_error === true ||
    (typeof resultMetadata?.error === "string" && resultMetadata.error.trim().length > 0);
  if (hasExplicitMetaError) {
    return {
      status: result?.status ?? command?.status ?? "failed",
      exitCode: explicitExit != null && explicitExit !== 0 ? explicitExit : 1,
    };
  }
  const skipTextInference = executionKind === "read" || executionKind === "search";
  const hasKnownExitOrStatus =
    (explicitExit != null && explicitExit !== 0) ||
    FAILURE_STATUS.test(status) ||
    explicitExit === 0 ||
    SUCCESS_STATUSES.has(status);
  if (hasKnownExitOrStatus) {
    if ((explicitExit != null && explicitExit !== 0) || FAILURE_STATUS.test(status)) {
      return { status: result?.status ?? command?.status ?? "failed", exitCode: explicitExit ?? 1 };
    }
    return { status: result?.status ?? command?.status ?? "completed", exitCode: 0 };
  }
  const resultText = cleanText(result?.text);
  const textExit = !skipTextInference ? exitCodeFromText(resultText) : null;
  const exitCode = explicitExit ?? textExit;

  if ((exitCode != null && exitCode !== 0) || FAILURE_STATUS.test(status)) {
    return { status: result?.status ?? command?.status ?? "failed", exitCode: exitCode ?? 1 };
  }
  if (exitCode === 0 || SUCCESS_STATUSES.has(status)) {
    return { status: result?.status ?? command?.status ?? "completed", exitCode: 0 };
  }
  if (skipTextInference && readSearchFailureText(resultText)) {
    return { status: "failed", exitCode: exitCode ?? 1 };
  }
  if (!skipTextInference && failureText(resultText)) {
    return { status: "failed", exitCode: exitCode ?? 1 };
  }
  if (command && result && (resultText || ["read", "search", "file_change"].includes(executionKind))) {
    return { status: "completed", exitCode: 0 };
  }
  return { status: result?.status ?? command?.status ?? null, exitCode: exitCode ?? null };
}

function applyOutcome(part, outcome) {
  if (!part || !outcome) return;
  if (outcome.status != null) part.status = outcome.status;
  if (outcome.exitCode != null) part.exit_code = outcome.exitCode;
}

function readSearchFailureText(value) {
  const text = String(value ?? "");
  if (!text) return false;
  return /^(?:(?:The\s+)?command|Process)\s+exited\s+with\s+code\s+[1-9]\d*\b/i.test(text)
    || /^(?:(?:cat|head|tail|sed|awk|ls|find|fd|rg|grep|egrep|fgrep|bat|tree):\s+[^\n]*(?:no such file|cannot open|cannot access|permission denied|is a directory|not a directory|invalid|os error\s+\d+)|(?:error|fatal):\s+(?:enoent|eacces|eisdir|enotdir|no such file|permission denied|file not found|cannot read|cannot access|failed to read|invalid path|path\b[^\n]*does not exist)|(?:enoent|eacces|eisdir|enotdir):\s+|file (?:does not exist|not found)\b|no such file or directory\b)/i.test(text);
}

function failureText(value) {
  return /(?:(?:^|\n)\s*(?:(?:The\s+)?command|Process)\s+exited\s+with\s+code|process exited with code|exit code|exited with status)\s*[:=]?\s*[1-9]\d*\b/i.test(value)
    || /(?:^|\n)(?:error|failed|failure|fatal):\s+/i.test(value)
    || /(?:^|\n)usage:\s+git\b/i.test(value);
}

function exitCodeFromText(value) {
  const match = String(value ?? "").match(
    /(?:(?:^|\n)\s*(?:(?:The\s+)?command|Process)\s+exited\s+with\s+code|process exited with code|exit code|exited with status)\s*[:=]?\s*(-?\d+)\b/i,
  );
  return match ? Number(match[1]) : null;
}

function extractExplicitLineRange(command, candidate) {
  const cmd = String(command ?? "");
  const sedMatch = cmd.match(/\bsed\b[^\n;|&]*?\s-(?:n\b|-quiet\b|-silent\b)[^\n;|&]*?\s['"]?(\d+)(?:\s*,\s*(\d+))?p['"]?/i);
  if (sedMatch) {
    const start = integer(sedMatch[1]);
    return { start, end: sedMatch[2] != null ? integer(sedMatch[2]) : start };
  }
  const headMatch = cmd.match(/(?:^|\s)head\s+(?:-n\s*(\d+)|-(\d+))\b/);
  if (headMatch) {
    const count = integer(headMatch[1] ?? headMatch[2]);
    return count != null && count > 0 ? { start: 1, end: count } : { start: null, end: null };
  }
  const tailMatch = cmd.match(/(?:^|\s)tail\s+(?:-n\s*\+(\d+)|\+(\d+))\b/);
  if (tailMatch) {
    const start = integer(tailMatch[1] ?? tailMatch[2]);
    return start != null && start > 0 ? { start, end: null } : { start: null, end: null };
  }
  const rawCandidate = String(candidate ?? "");
  const hashMatch = rawCandidate.match(/#L(\d+)(?:-L?(\d+))?$/i);
  if (hashMatch) {
    return { start: integer(hashMatch[1]), end: hashMatch[2] != null ? integer(hashMatch[2]) : null };
  }
  if (!/^https?:\/\//i.test(rawCandidate)) {
    const colonMatch = rawCandidate.match(/:(\d+)(?:-(\d+))?$/);
    if (colonMatch) {
      return { start: integer(colonMatch[1]), end: colonMatch[2] != null ? integer(colonMatch[2]) : null };
    }
  }
  return { start: null, end: null };
}

export function extractLocation(command, cwd, metadata = {}) {
  const args = metadata.tool_input ?? metadata.args ?? metadata.arguments ?? {};
  const explicit =
    metadata.file_path ?? metadata.filePath ?? metadata.path ?? metadata.AbsolutePath ??
    args.AbsolutePath ?? args.TargetFile ?? args.target_file ?? args.file_path ?? args.path ?? args.Url ?? args.url;
  const source = String(explicit ?? command ?? "").trim();
  if (!source) return null;
  const cleaned = source
    .replace(/^file:\/\//, "")
    .replace(/^['"]|['"]$/g, "")
    .replace(/[;,|]+$/, "")
    .trim();
  const pathMatches = cleaned.match(/(?:^|\s)(~?(?:\.{0,2}\/|\/|[A-Za-z]:[\\/])[^\s'";,|]+|[^\s'";,|]+\.[A-Za-z0-9_-]+(?:#L\d+(?:-L?\d+)?|:\d+(?:-\d+)?)?)(?:\s|$)/g);
  const candidate = explicit ? cleaned : pathMatches?.at(-1)?.trim();
  if (!candidate) return null;
  const bareCandidate = /^https?:\/\//i.test(candidate)
    ? candidate.replace(/#L\d+(?:-L?\d+)?$/i, "")
    : candidate.replace(/(?:#L\d+(?:-L?\d+)?|:\d+(?:-\d+)?)$/i, "");
  const filePath = normalizePath(bareCandidate, cwd);
  const range = extractExplicitLineRange(command, candidate);
  const lineStart = integer(
    metadata.line_start ?? metadata.lineStart ?? metadata.offset ?? args.StartLine ?? args.start_line ?? args.line_start,
  ) ?? range.start;
  const explicitEnd = integer(
    metadata.line_end ?? metadata.lineEnd ?? args.EndLine ?? args.end_line ?? args.line_end,
  );
  const limit = integer(metadata.line_limit ?? metadata.lineLimit ?? metadata.limit ?? args.limit);
  const lineEnd = explicitEnd ?? (lineStart != null && limit != null && limit > 0 ? lineStart + limit - 1 : range.end);
  return { filePath, lineStart, lineEnd };
}

function formatLocation(location) {
  if (location.lineStart == null) return location.filePath;
  return `${location.filePath}:${location.lineStart}${location.lineEnd != null ? `-${location.lineEnd}` : ""}`;
}

function setExecutionMetadata(part, metadata, executionKind, location, writeMeta = writeMetadata) {
  metadata.execution_kind = executionKind;
  if (location) {
    metadata.file_path = location.filePath;
    if (location.lineStart != null) metadata.line_start = location.lineStart;
    if (location.lineEnd != null) metadata.line_end = location.lineEnd;
  }
  writeMeta(part, metadata);
}

function clearPayloadBudgetMetadata(metadata) {
  for (const key of [
    "truncated", "original_chars", "display_chars", "display_budget_chars",
    "compacted_for_browsing", "compaction_budget_chars",
  ]) {
    delete metadata[key];
  }
}

function markUnclassified(part, metadata, writeMeta = writeMetadata) {
  metadata.execution_kind = "unclassified";
  writeMeta(part, metadata);
}

function setFileChangeCard(part, metadata, writeMeta = writeMetadata) {
  const card = part.content_card ?? metadata.content_card ?? metadata.contentCard;
  if (card && typeof card === "object") {
    if (typeof card.kind === "string" && card.kind.includes(".")) {
      card.kind = `${card.kind.slice(0, card.kind.lastIndexOf("."))}.file-change`;
    } else if (typeof card.type === "string") {
      card.type = "file-change";
    }
    card.renderer = "diff";
    part.content_card = card;
    delete metadata.content_card;
    delete metadata.contentCard;
  }
  metadata.execution_kind = "file_change";
  writeMeta(part, metadata);
}

function setEmptyFileChangeResultCard(part, metadata, writeMeta = writeMetadata) {
  const card = part.content_card ?? metadata.content_card ?? metadata.contentCard;
  if (card && typeof card === "object") {
    if (typeof card.kind === "string" && card.kind.includes(".")) {
      card.kind = `${card.kind.slice(0, card.kind.lastIndexOf("."))}.result`;
    } else if (typeof card.type === "string") {
      card.type = "result";
    }
    card.renderer = "terminal_output";
    part.content_card = card;
    delete metadata.content_card;
    delete metadata.contentCard;
  }
  metadata.execution_kind = "file_change";
  writeMeta(part, metadata);
}

function isEmptyResultPayload(part, getMeta = (p) => parseMetadata(p.metadata_json)) {
  if (!part || typeof part !== "object" || isCommandPart(part) || !isResultPart(part)) return false;
  const metadata = getMeta(part);
  const executionKind = metadata.execution_kind ?? metadata.executionKind;
  if (executionKind !== "shell" && executionKind !== "unclassified" && executionKind !== "plan") {
    return false;
  }
  if (isFailure(part)) return false;
  const text = cleanText(part.text);
  const emptyPayload = !text
    ? isSuccessful(part)
    : /^(?:\{\}|\[\]|null|undefined)$/i.test(text) ||
      /(?:^|\n)Output:\s*(?:\{\}|\[\]|null|undefined)\s*$/i.test(text);
  return emptyPayload;
}

export function run(sessions, ctx = {}) {
  for (const session of sessions) {
    normalizeSessionPayload(session, ctx.options);
  }
  return sessions;
}

export const executionAndDiffPass = Object.freeze({
  id: "execution-and-diff",
  after: Object.freeze(["terminal-text"]),
  run,
});
