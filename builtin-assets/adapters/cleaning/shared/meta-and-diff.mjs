/**
 * @file Pure metadata, path normalization, diff canonicalization, and terminal text helpers.
 * Zero node:* imports and zero host I/O calls.
 */

export const PAYLOAD_POLICY_VERSION = 17;

export const SUCCESS_STATUSES = new Set([
  "success",
  "succeeded",
  "completed",
  "complete",
  "done",
  "ok",
]);
export const FAILURE_STATUS =
  /^(error|failed|failure|cancelled|canceled|interrupted|timeout|timed_out)$/i;

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(
      ([, entry]) => entry !== null && entry !== undefined && entry !== "",
    ),
  );
}

const CR_LF_RE = /\r\n/g;
const CR_ANY_RE = /\r\n?/g;
const ANSI_OSC_RE = /\u001B\][^\u0007]*(?:\u0007|\u001B\\)/g;
const ANSI_CSI_RE = /\u001B\[[0-?]*[ -/]*[@-~]/g;
const CONTROL_CHARS_RE = /[\u0000\u0008\u000B\u000C\u000E-\u001F\u007F]/g;
const HAS_CONTROL_CHARS_RE = /[\u0000\u0008\u000B\u000C\u000E-\u001F\u007F]/;
const TRAILING_LINE_WS_RE = /[^\S\n]+(?=\n|$)/g;
const HAS_TRAILING_LINE_WS_RE = /[^\S\n](?:\n|$)/;
const MULTI_NEWLINE_RE = /\n{3,}/g;
const HAS_MULTI_NEWLINE_RE = /\n{3,}/;
const ENVELOPE_HEADER_RE =
  /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;

export function cleanText(value) {
  let text = String(value ?? "");
  if (!text) return "";
  if (text.includes("\r")) text = text.replace(CR_ANY_RE, "\n");
  if (text.includes("\u001B")) {
    text = text.replace(ANSI_OSC_RE, "").replace(ANSI_CSI_RE, "");
  }
  if (HAS_TRAILING_LINE_WS_RE.test(text)) {
    text = text.replace(TRAILING_LINE_WS_RE, "");
  }
  return text.trim();
}

export function executionTextValue(value, depth = 0) {
  if (value == null || depth > 6) return "";
  if (typeof value === "string") {
    const source = value.trim();
    if (source.startsWith("[") || source.startsWith("{") || source.startsWith('"')) {
      try {
        return executionTextValue(JSON.parse(source), depth + 1);
      } catch {
        // Not valid JSON, keep as-is.
      }
    }
    return value;
  }
  if (typeof value === "boolean") return value ? "true" : "false";
  if (typeof value === "number") return String(value);
  if (Array.isArray(value)) {
    const fragmentKeys = new Set([
      "stdout",
      "stderr",
      "output",
      "result",
      "content",
      "text",
      "message",
    ]);
    const structuredFragments =
      value.length > 0 &&
      value.every(
        (entry) =>
          entry &&
          typeof entry === "object" &&
          Object.keys(entry).some((key) => fragmentKeys.has(key)),
      );
    if (!structuredFragments) return JSON.stringify(value, null, 2);
    const parts = [];
    let lastEndedWithNewline = false;
    for (const entry of value) {
      const fragment = executionTextValue(entry, depth + 1);
      if (!fragment) continue;
      if (parts.length > 0 && !lastEndedWithNewline && !fragment.startsWith("\n")) {
        parts.push("\n");
      }
      parts.push(fragment);
      lastEndedWithNewline = fragment.endsWith("\n");
    }
    return parts.join("");
  }
  if (typeof value === "object") {
    const streams = ["stdout", "stderr"]
      .map((key) => executionTextValue(value[key], depth + 1))
      .filter((entry) => entry.trim());
    if (streams.length > 0) return streams.join("\n");
    for (const key of ["output", "result", "content", "text", "message"]) {
      if (value[key] != null) return executionTextValue(value[key], depth + 1);
    }
    return JSON.stringify(value, null, 2);
  }
  return String(value);
}

export function normalizeTerminalText(value) {
  let text = String(value ?? "");
  if (!text) return "";
  if (text.includes("\r")) text = text.replace(CR_LF_RE, "\n");
  if (text.includes("\u001B")) {
    text = text.replace(ANSI_OSC_RE, "").replace(ANSI_CSI_RE, "");
  }
  if (HAS_CONTROL_CHARS_RE.test(text)) {
    text = text.replace(CONTROL_CHARS_RE, "");
  }
  if (text.includes("\r")) {
    text = text
      .split("\n")
      .map((line) => (line.includes("\r") ? line.slice(line.lastIndexOf("\r") + 1) : line).trimEnd())
      .join("\n");
  } else if (HAS_TRAILING_LINE_WS_RE.test(text)) {
    text = text.replace(TRAILING_LINE_WS_RE, "");
  }
  text = text.trim();
  return HAS_MULTI_NEWLINE_RE.test(text) ? text.replace(MULTI_NEWLINE_RE, "\n\n") : text;
}

function stripExecutionEnvelopeSlice(value) {
  const text = String(value ?? "");
  let cursor = 0;
  let matched = false;
  const len = text.length;
  while (cursor <= len) {
    const nl = text.indexOf("\n", cursor);
    const lineEnd = nl === -1 ? len : nl;
    const line = text.slice(cursor, lineEnd).trim();
    if (ENVELOPE_HEADER_RE.test(line)) {
      matched = true;
      if (nl === -1) return { matched: true, body: "" };
      cursor = nl + 1;
    } else if (matched && !line) {
      if (nl === -1) return { matched: true, body: "" };
      cursor = nl + 1;
    } else {
      break;
    }
  }
  return matched ? { matched: true, body: text.slice(cursor) } : { matched: false, body: value };
}

export function stripExecutionEnvelope(value) {
  const { matched, body } = stripExecutionEnvelopeSlice(value);
  return matched ? normalizeTerminalText(body) : value;
}

export function normalizeExecutionResultText(value) {
  const normalized = normalizeTerminalText(executionTextValue(value));
  const { matched, body } = stripExecutionEnvelopeSlice(normalized);
  if (!matched) return normalized;
  const trimmed = body.trim();
  if (!trimmed) return "";
  const first = trimmed[0];
  if (first === "[" || first === "{" || first === '"') {
    const inner = executionTextValue(trimmed);
    if (inner !== trimmed) return normalizeTerminalText(inner);
  }
  return trimmed;
}

export function normalizeExecutionCommandText(value) {
  const source = String(value ?? "").trim();
  if (source.startsWith("{") || source.startsWith('"')) {
    try {
      const parsed = JSON.parse(source);
      if (typeof parsed === "string") return normalizeTerminalText(parsed);
      if (parsed && typeof parsed === "object") {
        const command = parsed.command || parsed.cmd || parsed.shell_command;
        if (typeof command === "string") return normalizeTerminalText(command);
      }
    } catch {
      // Keep source.
    }
  }
  return normalizeTerminalText(value);
}

export function parseMetadata(value) {
  if (!value) return {};
  if (typeof value === "object" && !Array.isArray(value)) return { ...value };
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed)
      ? { ...parsed }
      : {};
  } catch {
    return {};
  }
}

export function writeMetadata(part, metadata) {
  metadata.payload_policy_version = PAYLOAD_POLICY_VERSION;
  part.metadata_json = JSON.stringify(metadata);
}

export function integer(value) {
  if (Number.isInteger(value)) return value;
  return /^-?\d+$/.test(String(value ?? "")) ? Number(value) : null;
}

function isAbsoluteLexicalPath(raw) {
  return raw.startsWith("/") || /^[A-Za-z]:[\\/]/.test(raw) || raw.startsWith("\\\\");
}

function normalizePosixLexical(raw) {
  if (!raw) return ".";
  if (/^https?:\/\//i.test(raw)) return raw;
  const hasWindowsDrive = /^[A-Za-z]:[\\/]/.test(raw);
  const drivePrefix = hasWindowsDrive ? raw.slice(0, 2) : "";
  const body = hasWindowsDrive ? raw.slice(2) : raw;
  const unified = body.replace(/\\/g, "/");
  const isAbs = unified.startsWith("/");
  const hasTrailingSlash = unified.length > 1 && unified.endsWith("/");
  const parts = [];
  for (const segment of unified.split("/")) {
    if (!segment || segment === ".") continue;
    if (segment === "..") {
      if (parts.length > 0 && parts[parts.length - 1] !== "..") {
        parts.pop();
      } else if (!isAbs) {
        parts.push("..");
      }
      continue;
    }
    parts.push(segment);
  }
  const joined = parts.join("/");
  if (hasWindowsDrive) {
    const suffix = joined ? `/${joined}` : "/";
    return `${drivePrefix}${suffix}${hasTrailingSlash && joined ? "/" : ""}`;
  }
  if (isAbs) {
    return joined ? `/${joined}${hasTrailingSlash ? "/" : ""}` : "/";
  }
  if (!joined) return ".";
  return `${joined}${hasTrailingSlash ? "/" : ""}`;
}

export function normalizePath(value, cwd) {
  const raw = String(value ?? "");
  if (!raw) return "";
  if (/^https?:\/\//i.test(raw)) return raw;
  if (isAbsoluteLexicalPath(raw) || !cwd) {
    return normalizePosixLexical(raw);
  }
  const base = String(cwd).replace(/[\\/]+$/, "");
  return normalizePosixLexical(`${base}/${raw}`);
}

export function executionIdOf(part) {
  return typeof part?.source_execution_id === "string" && part.source_execution_id.trim()
    ? part.source_execution_id.trim()
    : null;
}

export function cardTypeOf(part, metadata) {
  let card = part?.content_card;
  if (!card) {
    const resolvedMeta = metadata ?? parseMetadata(part?.metadata_json);
    card = resolvedMeta.content_card ?? resolvedMeta.contentCard;
  }
  const kind = typeof card?.kind === "string" ? card.kind : card?.type;
  return typeof kind === "string" ? kind.slice(kind.lastIndexOf(".") + 1) : null;
}

export function isCommandPart(part) {
  return (
    part?.kind === "command" ||
    part?.command != null ||
    cardTypeOf(part) === "command"
  );
}

export function isResultPart(part) {
  if (
    part?.kind === "file_change" ||
    cardTypeOf(part) === "result" ||
    part?.kind === "result"
  ) {
    return true;
  }
  const rawMeta = part?.metadata_json;
  if (typeof rawMeta === "string") {
    if (
      !rawMeta.includes("result")
      && !rawMeta.includes("RUN_COMMAND")
      && !rawMeta.includes("TOOL_RESULT")
    ) {
      return false;
    }
  } else if (!rawMeta || typeof rawMeta !== "object") {
    return false;
  }
  const meta = parseMetadata(rawMeta);
  const type = meta.type ?? meta.source_type;
  return type === "result" || type === "RUN_COMMAND" || type === "TOOL_RESULT";
}

export function isSuccessful(part) {
  return (
    part?.exit_code === 0 ||
    SUCCESS_STATUSES.has(String(part?.status ?? "").toLowerCase())
  );
}

export function isFailure(part) {
  return (
    (typeof part?.exit_code === "number" && part.exit_code !== 0) ||
    FAILURE_STATUS.test(String(part?.status ?? ""))
  );
}

export function diagnosticText(part, metadata) {
  const stderr = metadata.stderr ?? metadata.error ?? metadata.diagnostic;
  return cleanText(stderr == null ? part.text : stderr);
}

export function splitFileChangeParts(parts) {
  return parts.flatMap((part) => {
    if (!part || typeof part !== "object" || part.kind !== "file_change" || !part.text) {
      return [part];
    }
    const files = splitUnifiedDiffFiles(part.text);
    if (files.length < 2) return [part];

    const metadata = parseMetadata(part.metadata_json);
    return files.map(({ filePath, text }, index) => {
      const filePart = {
        ...part,
        text,
        content_card: part.content_card ? { ...part.content_card } : part.content_card,
      };
      writeMetadata(filePart, {
        ...metadata,
        ...(filePath ? { file_path: filePath } : {}),
        file_change_index: index + 1,
        file_change_count: files.length,
      });
      return filePart;
    });
  });
}

export function splitUnifiedDiffFiles(value) {
  const text = String(value ?? "").trimEnd();
  if (!text) return [];
  const lines = text.split("\n");
  let starts = lines.flatMap((line, index) =>
    line.startsWith("diff --git ") ? [index] : [],
  );
  if (starts.length < 2) {
    starts = lines.flatMap((line, index) =>
      isUnifiedFileHeaderPair(line, lines[index + 1]) ? [index] : [],
    );
  }
  if (starts.length < 2) return [{ filePath: diffFilePath(text), text }];
  if (starts[0] > 0) starts[0] = 0;

  return starts.map((start, index) => {
    const fileText = lines
      .slice(start, starts[index + 1] ?? lines.length)
      .join("\n")
      .trimEnd();
    return { filePath: diffFilePath(fileText), text: fileText };
  });
}

export function isUnifiedFileHeaderPair(oldLine, newLine) {
  if (!oldLine?.startsWith("--- ") || !newLine?.startsWith("+++ ")) return false;
  const oldPath = oldLine.slice(4).split("\t", 1)[0].trim();
  const newPath = newLine.slice(4).split("\t", 1)[0].trim();
  if (oldPath === "/dev/null" || newPath === "/dev/null") return true;
  const decodedOld = decodeDiffPath(oldPath);
  const decodedNew = decodeDiffPath(newPath);
  return (
    decodedOld === decodedNew ||
    (oldPath.startsWith("a/") && newPath.startsWith("b/"))
  );
}

export function diffFilePath(value) {
  const lines = String(value ?? "").split("\n");
  const renamed = lines
    .find((line) => line.startsWith("rename to "))
    ?.slice("rename to ".length);
  if (renamed) return decodeDiffPath(renamed);

  const newPath = lines.find((line) => line.startsWith("+++ "))?.slice(4);
  const oldPath = lines.find((line) => line.startsWith("--- "))?.slice(4);
  for (const candidate of [newPath, oldPath]) {
    const decoded = decodeDiffPath(candidate);
    if (decoded && decoded !== "/dev/null") return decoded;
  }

  const binary = lines.find((line) =>
    /^Binary files .+ and .+ differ$/.test(line),
  );
  if (binary) {
    const separator = binary.lastIndexOf(" and ");
    const decoded = decodeDiffPath(
      binary.slice(separator + 5, -" differ".length),
    );
    if (decoded) return decoded;
  }

  const gitHeader = lines.find((line) => line.startsWith("diff --git "));
  const quoted = gitHeader?.match(/^diff --git "a\/(.*)" "b\/(.*)"$/);
  if (quoted) return decodeDiffPath(`"b/${quoted[2]}"`);
  const unquoted = gitHeader?.match(/^diff --git a\/(\S+) b\/(\S+)$/);
  return decodeDiffPath(unquoted?.[2]);
}

export function decodeDiffPath(value) {
  let candidate = String(value ?? "").split("\t", 1)[0].trim();
  if (!candidate) return null;
  if (candidate.startsWith('"') && candidate.endsWith('"')) {
    try {
      candidate = JSON.parse(candidate);
    } catch {
      candidate = candidate.slice(1, -1);
    }
  }
  return candidate.replace(/^[ab]\//, "") || null;
}

export function canonicalUnifiedDiff(value) {
  const text = cleanText(value);
  if (!text) return null;
  const lines = text.split("\n");
  const marker = lines.findIndex((line) => line.trim() === "[diff_block_start]");
  const start = lines.findIndex(
    (line) =>
      line.startsWith("diff --git ") ||
      line.startsWith("--- ") ||
      /^Binary files /.test(line),
  );
  const selectedStart = start >= 0 ? start : marker >= 0 ? marker + 1 : 0;
  const markerEnd =
    marker >= 0
      ? lines.findIndex(
          (line, index) => index > marker && line.trim() === "[diff_block_end]",
        )
      : -1;
  let selected = lines
    .slice(selectedStart, markerEnd >= 0 ? markerEnd : undefined)
    .filter((line) => !/^\[diff_block_(?:start|end)\]$/i.test(line.trim()))
    .filter(
      (line) =>
        !/^(Script completed|Wall time|Process exited|Original token count|Output:|Created At:|Completed At:)\b/i.test(
          line.trim(),
        ),
    )
    .join("\n")
    .trimEnd();
  if (selected.startsWith("@@")) {
    const filePath = diffFilePathFromEnvelope(text);
    if (filePath) {
      const gitPath = filePath.replace(/^[./\\]+/, "").replaceAll("\\", "/");
      selected = [
        `diff --git a/${gitPath} b/${gitPath}`,
        `--- a/${gitPath}`,
        `+++ b/${gitPath}`,
        selected,
      ].join("\n");
    }
  }
  return selected || null;
}

function diffFilePathFromEnvelope(value) {
  const candidate =
    String(value ?? "").match(
      /changes were made[^\n]*?\bto:\s*(.+?)\. If relevant/i,
    )?.[1] ??
    String(value ?? "").match(/Created file\s+(\S+)\s+with requested content/i)?.[1] ??
    null;
  if (!candidate) return null;
  const withoutScheme = candidate.replace(/^file:\/\//i, "").trim();
  try {
    return decodeURIComponent(withoutScheme);
  } catch {
    return withoutScheme;
  }
}
