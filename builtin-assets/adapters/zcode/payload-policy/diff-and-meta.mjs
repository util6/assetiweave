import path from "node:path";

export const PAYLOAD_POLICY_VERSION = 14;

export const SUCCESS_STATUSES = new Set(["success", "succeeded", "completed", "complete", "done", "ok"]);
export const FAILURE_STATUS = /^(error|failed|failure|cancelled|canceled|interrupted|timeout|timed_out)$/i;

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function cleanText(value) {
  return String(value ?? "")
    .replace(/\r\n?/g, "\n")
    .replace(/\u001B\][^\u0007]*(?:\u0007|\u001B\\)/g, "")
    .replace(/\u001B\[[0-?]*[ -/]*[@-~]/g, "")
    .split("\n")
    .map((line) => (line.includes("\r") ? line.slice(line.lastIndexOf("\r") + 1) : line).trimEnd())
    .join("\n")
    .trim();
}

export function parseMetadata(value) {
  if (!value) return {};
  if (typeof value === "object" && !Array.isArray(value)) return { ...value };
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? { ...parsed } : {};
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

export function normalizePath(value, cwd) {
  return path.normalize(path.isAbsolute(value) || !cwd ? value : path.resolve(cwd, value));
}

export function executionIdOf(part) {
  return typeof part?.source_execution_id === "string" && part.source_execution_id.trim()
    ? part.source_execution_id.trim()
    : null;
}

export function cardTypeOf(part, metadata = parseMetadata(part?.metadata_json)) {
  const card = part?.content_card ?? metadata.content_card ?? metadata.contentCard;
  const kind = typeof card?.kind === "string" ? card.kind : card?.type;
  return typeof kind === "string" ? kind.slice(kind.lastIndexOf(".") + 1) : null;
}

export function isCommandPart(part) {
  return part?.kind === "command" || part?.command != null || cardTypeOf(part) === "command";
}

export function isResultPart(part) {
  if (part?.kind === "file_change" || cardTypeOf(part) === "result" || part?.kind === "result") {
    return true;
  }
  const meta = parseMetadata(part?.metadata_json);
  const type = meta.type ?? meta.source_type;
  return type === "result" || type === "RUN_COMMAND" || type === "TOOL_RESULT";
}

export function isSuccessful(part) {
  return part?.exit_code === 0 || SUCCESS_STATUSES.has(String(part?.status ?? "").toLowerCase());
}

export function isFailure(part) {
  return (typeof part?.exit_code === "number" && part.exit_code !== 0)
    || FAILURE_STATUS.test(String(part?.status ?? ""));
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

function splitUnifiedDiffFiles(value) {
  const text = String(value ?? "").trimEnd();
  if (!text) return [];
  const lines = text.split("\n");
  let starts = lines.flatMap((line, index) => line.startsWith("diff --git ") ? [index] : []);
  if (starts.length < 2) {
    starts = lines.flatMap((line, index) => (
      isUnifiedFileHeaderPair(line, lines[index + 1]) ? [index] : []
    ));
  }
  if (starts.length < 2) return [{ filePath: diffFilePath(text), text }];
  if (starts[0] > 0) starts[0] = 0;

  return starts.map((start, index) => {
    const fileText = lines.slice(start, starts[index + 1] ?? lines.length).join("\n").trimEnd();
    return { filePath: diffFilePath(fileText), text: fileText };
  });
}

function isUnifiedFileHeaderPair(oldLine, newLine) {
  if (!oldLine?.startsWith("--- ") || !newLine?.startsWith("+++ ")) return false;
  const oldPath = oldLine.slice(4).split("\t", 1)[0].trim();
  const newPath = newLine.slice(4).split("\t", 1)[0].trim();
  if (oldPath === "/dev/null" || newPath === "/dev/null") return true;
  const decodedOld = decodeDiffPath(oldPath);
  const decodedNew = decodeDiffPath(newPath);
  return decodedOld === decodedNew
    || (oldPath.startsWith("a/") && newPath.startsWith("b/"));
}

function diffFilePath(value) {
  const lines = String(value ?? "").split("\n");
  const renamed = lines.find((line) => line.startsWith("rename to "))?.slice("rename to ".length);
  if (renamed) return decodeDiffPath(renamed);

  const newPath = lines.find((line) => line.startsWith("+++ "))?.slice(4);
  const oldPath = lines.find((line) => line.startsWith("--- "))?.slice(4);
  for (const candidate of [newPath, oldPath]) {
    const decoded = decodeDiffPath(candidate);
    if (decoded && decoded !== "/dev/null") return decoded;
  }

  const binary = lines.find((line) => /^Binary files .+ and .+ differ$/.test(line));
  if (binary) {
    const separator = binary.lastIndexOf(" and ");
    const decoded = decodeDiffPath(binary.slice(separator + 5, -" differ".length));
    if (decoded) return decoded;
  }

  const gitHeader = lines.find((line) => line.startsWith("diff --git "));
  const quoted = gitHeader?.match(/^diff --git "a\/(.*)" "b\/(.*)"$/);
  if (quoted) return decodeDiffPath(`"b/${quoted[2]}"`);
  const unquoted = gitHeader?.match(/^diff --git a\/(\S+) b\/(\S+)$/);
  return decodeDiffPath(unquoted?.[2]);
}

function decodeDiffPath(value) {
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
  const start = lines.findIndex((line) => line.startsWith("diff --git ") || line.startsWith("--- ") || /^Binary files /.test(line));
  const selectedStart = start >= 0 ? start : marker >= 0 ? marker + 1 : 0;
  const markerEnd = marker >= 0
    ? lines.findIndex((line, index) => index > marker && line.trim() === "[diff_block_end]")
    : -1;
  let selected = lines.slice(selectedStart, markerEnd >= 0 ? markerEnd : undefined)
    .filter((line) => !/^\[diff_block_(?:start|end)\]$/i.test(line.trim()))
    .filter((line) => !/^(Script completed|Wall time|Process exited|Original token count|Output:|Created At:|Completed At:)\b/i.test(line.trim()))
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
  const candidate = String(value ?? "").match(/changes were made[^\n]*?\bto:\s*(.+?)\. If relevant/i)?.[1]
    ?? String(value ?? "").match(/Created file\s+(\S+)\s+with requested content/i)?.[1]
    ?? null;
  if (!candidate) return null;
  const withoutScheme = candidate.replace(/^file:\/\//i, "").trim();
  try {
    return decodeURIComponent(withoutScheme);
  } catch {
    return withoutScheme;
  }
}
