/**
 * @file Canonical unified diff builders for Codex `patch_apply_end` and `apply_patch` calls.
 * Zero `node:*` imports.
 */
import { isAbsolutePath, relativePath } from "./json-text.mjs";

export function normalizedDiffPath(filePath, projectPath) {
  const source = String(filePath ?? "").trim();
  if (!source) return null;
  if (isAbsolutePath(source) && projectPath) {
    const relative = relativePath(projectPath, source);
    if (relative && relative !== ".." && !relative.startsWith("../")) return relative;
  }
  return source.replace(/^[./\\]+/, "").replaceAll("\\", "/") || null;
}

export function contentLines(value) {
  const text = String(value ?? "").replace(/\r\n?/g, "\n");
  const lines = text.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

export function addedFileDiff(filePath, content) {
  const lines = contentLines(content);
  return [
    `diff --git a/${filePath} b/${filePath}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ b/${filePath}`,
    `@@ -0,0 +1,${lines.length} @@`,
    ...lines.map((line) => `+${line}`),
  ].join("\n");
}

export function deletedFileDiff(filePath, content) {
  const lines = contentLines(content);
  return [
    `diff --git a/${filePath} b/${filePath}`,
    "deleted file mode 100644",
    `--- a/${filePath}`,
    "+++ /dev/null",
    `@@ -1,${lines.length} +0,0 @@`,
    ...lines.map((line) => `-${line}`),
  ].join("\n");
}

export function updatedFileDiff(oldPath, newPath, unifiedDiff) {
  const moved = oldPath !== newPath;
  const patchText = String(unifiedDiff ?? "").replace(/\r\n?/g, "\n").trim();
  if (patchText.startsWith("diff --git ")) return patchText;
  return [
    `diff --git a/${oldPath} b/${newPath}`,
    ...(moved ? [`rename from ${oldPath}`, `rename to ${newPath}`] : []),
    `--- a/${oldPath}`,
    `+++ b/${newPath}`,
    patchText,
  ].filter(Boolean).join("\n");
}

export function canonicalPatchChanges(changes, projectPath) {
  if (!changes || typeof changes !== "object" || Array.isArray(changes)) return null;
  const diffs = [];
  const files = [];
  for (const [sourcePath, change] of Object.entries(changes)) {
    if (!change || typeof change !== "object" || Array.isArray(change)) continue;
    const oldPath = normalizedDiffPath(sourcePath, projectPath);
    const newPath = normalizedDiffPath(change.move_path ?? change.movePath ?? sourcePath, projectPath);
    if (!oldPath || !newPath) continue;
    const changeType = String(change.type ?? "update").toLowerCase();
    if (changeType === "add" || changeType === "added" || changeType === "create") {
      diffs.push(addedFileDiff(newPath, change.content));
    } else if (changeType === "delete" || changeType === "deleted" || changeType === "remove") {
      diffs.push(deletedFileDiff(oldPath, change.content));
    } else {
      const unifiedDiff = change.unified_diff ?? change.unifiedDiff ?? change.patch;
      if (typeof unifiedDiff !== "string" || !unifiedDiff.trim()) continue;
      diffs.push(updatedFileDiff(oldPath, newPath, unifiedDiff));
    }
    files.push(newPath);
  }
  return diffs.length ? { diff: diffs.join("\n"), files } : null;
}

export function normalizedLegacyPatchHunks(lines) {
  const result = [];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (!line.startsWith("@@")) {
      index += 1;
      continue;
    }
    const hunkLines = [];
    index += 1;
    while (index < lines.length && !lines[index].startsWith("@@")) {
      hunkLines.push(lines[index]);
      index += 1;
    }
    const oldLines = hunkLines.filter((entry) => !entry.startsWith("+")).length;
    const newLines = hunkLines.filter((entry) => !entry.startsWith("-")).length;
    result.push(`@@ -1,${oldLines} +1,${newLines} @@`, ...hunkLines);
  }
  return result.join("\n");
}

export function canonicalLegacyApplyPatch(value, projectPath) {
  const lines = String(value ?? "").replace(/\r\n?/g, "\n").split("\n");
  const diffs = [];
  const files = [];
  for (let index = 0; index < lines.length; index += 1) {
    const header = lines[index].match(/^\*\*\* (Add|Delete|Update) File:\s*(.+?)\s*$/);
    if (!header) continue;
    const operation = header[1].toLowerCase();
    const oldPath = normalizedDiffPath(header[2], projectPath);
    let newPath = oldPath;
    const body = [];
    for (index += 1; index < lines.length; index += 1) {
      const move = lines[index].match(/^\*\*\* Move to:\s*(.+?)\s*$/);
      if (move) {
        newPath = normalizedDiffPath(move[1], projectPath);
        continue;
      }
      if (/^\*\*\* (?:Add|Delete|Update) File:/.test(lines[index]) || lines[index] === "*** End Patch") {
        index -= 1;
        break;
      }
      body.push(lines[index]);
    }
    if (!oldPath || !newPath) continue;
    if (operation === "add") {
      diffs.push(addedFileDiff(newPath, body.map((line) => (line.startsWith("+") ? line.slice(1) : line)).join("\n")));
    } else if (operation === "delete") {
      diffs.push(deletedFileDiff(oldPath, body.map((line) => (line.startsWith("-") ? line.slice(1) : line)).join("\n")));
    } else {
      const patchText = body.some((line) => /^@@ -\d/.test(line))
        ? body.join("\n")
        : normalizedLegacyPatchHunks(body);
      if (!patchText) continue;
      diffs.push(updatedFileDiff(oldPath, newPath, patchText));
    }
    files.push(newPath);
  }
  return diffs.length ? { diff: diffs.join("\n"), files } : null;
}
