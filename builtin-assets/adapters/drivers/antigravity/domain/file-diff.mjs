/**
 * @file Antigravity file-diff reconstruction for write_file / write_to_file / edit_file / replace_file_content.
 * Zero node:* imports.
 */
import { firstString } from "../lib/helpers.mjs";

export function fileOperationFromToolCall(call, knownFileContents, options = {}) {
  const mutateCache = options.mutateCache !== false;
  const executionId = options.executionId ?? call?.execution_id ?? null;
  const name = String(call?.name ?? "").toLowerCase();
  const args = call?.args;
  if (!args || typeof args !== "object") return null;
  if (![
    "write_to_file", "write_file",
    "replace_file_content", "edit_file",
    "delete_file", "move_file",
  ].includes(name)) {
    return null;
  }

  const targetFile = firstString(
    args.TargetFile, args.targetFile,
    args.Path, args.path,
    args.AbsolutePath, args.absolutePath,
    args.file_path, args.FilePath,
  );
  if (!targetFile) return null;

  if (name === "edit_file") {
    const target = firstString(args.Target, args.target);
    const replacement = firstString(args.Replacement, args.replacement) ?? "";
    return {
      name: "edit_file",
      executionId,
      targetFile,
      target,
      replacement,
    };
  }

  if (name === "write_file") {
    const content = firstString(args.Content, args.content, args.CodeContent, args.codeContent);
    const isAppend = args.Append === true || args.Append === "true" || args.append === true;
    const previous = knownFileContents?.get(targetFile);
    let finalContent = content;
    const oldContent = previous;
    if (isAppend && content != null) {
      finalContent = (previous ?? "") + content;
    }
    if (mutateCache && knownFileContents && finalContent != null) {
      knownFileContents.set(targetFile, finalContent);
    }
    return {
      name: "write_file",
      executionId,
      targetFile,
      content: finalContent,
      oldContent,
      isAppend,
    };
  }

  const content = firstString(args.CodeContent, args.codeContent, args.ReplacementContent, args.replacementContent);
  const oldContent = firstString(
    args.TargetContent,
    args.targetContent,
    name === "write_to_file" ? knownFileContents?.get(targetFile) : null,
  );
  const operation = {
    name,
    executionId,
    targetFile,
    content,
    oldContent,
  };
  if (mutateCache && knownFileContents && name === "write_to_file" && content != null) {
    knownFileContents.set(targetFile, content);
  }
  return operation;
}

export function commitFileOperationCache(operation, knownFileContents) {
  if (!operation || !knownFileContents) return;
  if ((operation.name === "write_file" || operation.name === "write_to_file") && operation.content != null) {
    knownFileContents.set(operation.targetFile, operation.content);
  }
}

export function matchPendingFileOperation(operations, resultText, executionId = null) {
  if (operations.length === 0) return null;
  if (executionId) {
    const exactIndex = operations.findIndex((operation) => operation.executionId === executionId);
    if (exactIndex >= 0) return operations.splice(exactIndex, 1)[0] ?? null;
  }
  const normalizedResult = String(resultText ?? "").toLowerCase();
  const matchIndex = operations.findIndex((operation) => {
    const target = operation.targetFile.toLowerCase();
    return normalizedResult.includes(target)
      || normalizedResult.includes(encodeURI(operation.targetFile).toLowerCase());
  });
  if (matchIndex < 0 && operations.length !== 1) return null;
  return operations.splice(matchIndex >= 0 ? matchIndex : 0, 1)[0] ?? null;
}

export function materializeFileChangeText(resultText, operation) {
  if (!operation || hasConcreteDiff(resultText)) return resultText;
  if ((operation.name === "write_to_file" || operation.name === "write_file") && operation.content != null) {
    return operation.oldContent != null
      ? replaceFileDiff(operation.targetFile, operation.oldContent, operation.content)
      : createFileDiff(operation.targetFile, operation.content);
  }
  if (operation.name === "replace_file_content" && operation.content != null && operation.oldContent != null) {
    return replaceFileDiff(operation.targetFile, operation.oldContent, operation.content);
  }
  if (operation.name === "edit_file" && (operation.target != null || operation.replacement != null)) {
    return editFileDiff(operation.targetFile, operation.target ?? "", operation.replacement ?? "", resultText);
  }
  return resultText;
}

export function editFileDiff(targetFile, target, replacement, resultText = "") {
  const paths = diffPath(targetFile);
  const oldLines = target ? diffLines(target).lines : [];
  const newLines = replacement ? diffLines(replacement).lines : [];

  let startLine = 1;
  const lineMatch = String(resultText).match(/starting at line\s+(\d+)/i);
  if (lineMatch) {
    startLine = parseInt(lineMatch[1], 10) || 1;
  }

  const oldLen = oldLines.length;
  const newLen = newLines.length;
  const deletions = oldLines.map((line) => `-${line}`);
  const additions = newLines.map((line) => `+${line}`);

  return [
    `diff --git ${paths.old} ${paths.next}`,
    `--- ${paths.old}`,
    `+++ ${paths.next}`,
    `@@ -${startLine},${oldLen} +${startLine},${newLen} @@`,
    ...deletions,
    ...additions,
  ].join("\n");
}

export function hasConcreteDiff(value) {
  const text = String(value ?? "");
  return text.includes("[diff_block_start]")
    || /^diff --git /m.test(text)
    || (/^--- .+/m.test(text) && /^\+\+\+ .+/m.test(text) && /^@@ /m.test(text));
}

function diffPath(value) {
  let filePath = String(value ?? "").trim().replace(/^file:\/\//i, "");
  try {
    filePath = decodeURIComponent(filePath);
  } catch {}
  const normalized = filePath.replaceAll("\\", "/").replace(/^\/+/, "");
  return { old: `a/${normalized}`, next: `b/${normalized}` };
}

function diffLines(value) {
  const text = String(value ?? "").replace(/\r\n?/g, "\n");
  const hasTrailingNewline = text.endsWith("\n");
  const lines = text.split("\n");
  if (hasTrailingNewline) lines.pop();
  return { lines, hasTrailingNewline };
}

export function createFileDiff(targetFile, content) {
  const paths = diffPath(targetFile);
  const { lines, hasTrailingNewline } = diffLines(content);
  const additions = lines.map((line) => `+${line}`);
  if (!hasTrailingNewline && lines.length > 0) additions.push("\\ No newline at end of file");
  const count = lines.length;
  return [
    `diff --git ${paths.old} ${paths.next}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ ${paths.next}`,
    `@@ -0,0 +1,${count} @@`,
    ...additions,
  ].join("\n");
}

export function replaceFileDiff(targetFile, oldContent, newContent) {
  const paths = diffPath(targetFile);
  const oldLines = diffLines(oldContent).lines;
  const newLines = diffLines(newContent).lines;
  return [
    `diff --git ${paths.old} ${paths.next}`,
    `--- ${paths.old}`,
    `+++ ${paths.next}`,
    `@@ -1,${oldLines.length} +1,${newLines.length} @@`,
    ...oldLines.map((line) => `-${line}`),
    ...newLines.map((line) => `+${line}`),
  ].join("\n");
}

export function operationFromMatchedCall(call, knownFileContents, options = {}) {
  if (!call || !call.args) return null;
  return fileOperationFromToolCall(call, knownFileContents, {
    mutateCache: options.mutateCache ?? false,
    executionId: options.executionId ?? call.execution_id ?? call.executionId ?? null,
  });
}
