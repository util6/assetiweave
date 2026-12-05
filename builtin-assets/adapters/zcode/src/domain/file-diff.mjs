import { compactJson } from "../lib/protocol.mjs";

export function decodeDiffPath(value) {
  let candidate = String(value ?? "").split("\t", 1)[0].trim();
  if (!candidate) return null;
  if (candidate.startsWith('"') && candidate.endsWith('"')) {
    try {
      const decoded = JSON.parse(candidate);
      if (typeof decoded === "string") candidate = decoded;
    } catch {
      candidate = candidate.slice(1, -1);
    }
  }
  return candidate.replace(/^[ab]\//, "") || null;
}

export function diffFilePath(value) {
  const lines = String(value ?? "").split("\n");
  const renamed = lines.find((line) => line.startsWith("rename to "))?.slice("rename to ".length);
  const newPath = lines.find((line) => line.startsWith("+++ "))?.slice(4);
  const oldPath = lines.find((line) => line.startsWith("--- "))?.slice(4);
  for (const candidate of [renamed, newPath, oldPath]) {
    const decoded = decodeDiffPath(candidate);
    if (decoded && decoded !== "/dev/null") return decoded;
  }
  const gitHeader = lines.find((line) => line.startsWith("diff --git "));
  const match = gitHeader?.match(/^diff --git a\/(\S+) b\/(\S+)$/);
  return decodeDiffPath(match?.[2]);
}

export function isUnifiedFileHeaderPair(oldLine, newLine) {
  if (!oldLine?.startsWith("--- ") || !newLine?.startsWith("+++ ")) return false;
  const oldPath = oldLine.slice(4).split("\t", 1)[0].trim();
  const newPath = newLine.slice(4).split("\t", 1)[0].trim();
  if (oldPath === "/dev/null" || newPath === "/dev/null") return true;
  const decodedOld = decodeDiffPath(oldPath);
  const decodedNew = decodeDiffPath(newPath);
  return decodedOld === decodedNew || (oldPath.startsWith("a/") && newPath.startsWith("b/"));
}

export function splitUnifiedDiffFiles(value) {
  const text = String(value ?? "").trimEnd();
  if (!text) return [];
  const lines = text.split("\n");
  let starts = lines.flatMap((line, index) => line.startsWith("diff --git ") ? [index] : []);
  if (starts.length < 2) {
    starts = lines.flatMap((line, index) => (
      index < lines.length - 1 && isUnifiedFileHeaderPair(line, lines[index + 1]) ? [index] : []
    ));
  }
  if (starts.length < 2) return [[diffFilePath(text), text]];
  if (starts[0] > 0) starts[0] = 0;

  const files = [];
  for (let index = 0; index < starts.length; index += 1) {
    const start = starts[index];
    const end = index + 1 < starts.length ? starts[index + 1] : lines.length;
    const diffText = lines.slice(start, end).join("\n").trimEnd();
    files.push([diffFilePath(diffText), diffText]);
  }
  return files;
}

export function splitFileChangeParts(parts) {
  const expanded = [];
  for (const part of parts) {
    if (part?.kind !== "file_change" || typeof part.text !== "string") {
      expanded.push(part);
      continue;
    }
    const files = splitUnifiedDiffFiles(part.text);
    if (files.length < 2) {
      expanded.push(part);
      continue;
    }
    let metadata = {};
    if (typeof part.metadata_json === "string") {
      try {
        const parsed = JSON.parse(part.metadata_json);
        if (parsed && typeof parsed === "object") metadata = parsed;
      } catch {
        // Keep empty metadata
      }
    }
    for (let index = 0; index < files.length; index += 1) {
      const [filePath, diffText] = files[index];
      const filePart = { ...part, text: diffText };
      if (part.content_card && typeof part.content_card === "object") {
        filePart.content_card = { ...part.content_card };
      }
      filePart.metadata_json = compactJson({
        ...metadata,
        ...(filePath ? { file_path: filePath } : {}),
        file_change_index: index + 1,
        file_change_count: files.length,
      });
      expanded.push(filePart);
    }
  }
  return expanded;
}
