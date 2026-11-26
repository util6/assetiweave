/**
 * @file 结构化补丁到统一 Diff 的领域转换
 */
import { stringField } from "../lib/json.mjs";

export function unifiedDiffFromStructuredPatch(result) {
  const hunks = result?.structuredPatch ?? result?.structured_patch;
  const filePath = stringField(result, ["filePath", "file_path", "path"]);
  if (!filePath || !Array.isArray(hunks) || hunks.length === 0) return null;
  const gitPath = filePath.replace(/^[./\\]+/, "").replaceAll("\\", "/");
  const lines = [
    `diff --git a/${gitPath} b/${gitPath}`,
    `--- a/${gitPath}`,
    `+++ b/${gitPath}`,
  ];
  for (const hunk of hunks) {
    const oldStart = Number.isInteger(hunk?.oldStart) ? hunk.oldStart : 1;
    const oldLines = Number.isInteger(hunk?.oldLines) ? hunk.oldLines : 0;
    const newStart = Number.isInteger(hunk?.newStart) ? hunk.newStart : 1;
    const newLines = Number.isInteger(hunk?.newLines) ? hunk.newLines : 0;
    lines.push(`@@ -${oldStart},${oldLines} +${newStart},${newLines} @@`);
    if (Array.isArray(hunk?.lines)) lines.push(...hunk.lines.map((line) => String(line)));
  }
  return lines.join("\n");
}
