import { emitWarning } from "../lib/protocol.mjs";
import { parseStructuredMetadata } from "./content-cards.mjs";

export const DEFAULT_PATCH_BUDGET_BYTES = 16 * 1024 * 1024;

export function getPatchBudget() {
  const envVal = process.env.ASSETIWEAVE_PATCH_BUDGET_BYTES;
  if (envVal) {
    const parsed = parseInt(envVal, 10);
    if (!isNaN(parsed) && parsed > 0) return parsed;
  }
  return DEFAULT_PATCH_BUDGET_BYTES;
}

export function canonicalSummaryDiff(entries) {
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
    totalBytes += Buffer.byteLength(patch, "utf8");
    validEntries.push({ filePath, patch, status: entry.status });
  }

  if (validEntries.length === 0) return null;

  const budget = getPatchBudget();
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

export function applySummaryDiffResult(part, result) {
  if (!part || !result) return false;
  if (result.reduced) {
    const textLines = [
      "# File changes reduced: patch payload exceeded safety budget",
      `# Total files changed: ${result.fileCount}`,
      `# Total original patch size: ${result.originalBytes} bytes`,
      "# Retained representation: available file paths and summary statistics",
      "",
      "Files:",
      ...result.filePaths.map((p) => `- ${p}`),
      "",
      "[Content truncated]",
    ];
    part.text = textLines.join("\n");
    const meta = parseStructuredMetadata(part.metadata_json);
    meta.truncated = true;
    meta.content_reduced = true;
    meta.original_file_count = result.fileCount;
    meta.original_bytes = result.originalBytes;
    meta.retained_representation = "file_paths_and_statistics";
    meta.truncation_reason = "patch_payload_exceeded_safety_budget";
    part.metadata_json = JSON.stringify(meta);

    emitWarning(
      `OpenCode summary diff content reduced (${result.fileCount} files, ${result.originalBytes} bytes): exceeded safety budget`,
    );
    return true;
  }

  part.text = result.text;
  return true;
}

export function attachSummaryDiff(parts, summaryDiffs) {
  const result = canonicalSummaryDiff(summaryDiffs);
  if (!result) return false;
  const target = parts.find((part) => part?.kind === "file_change" && !part.text);
  if (!target) return false;
  return applySummaryDiffResult(target, result);
}
