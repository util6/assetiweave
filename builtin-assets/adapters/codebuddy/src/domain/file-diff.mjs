export function createUnifiedNewFileDiff(targetPath, content) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const lines = String(content ?? "").replace(/\r\n/g, "\n").split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ b/${norm}`,
    `@@ -0,0 +1,${lines.length} @@`,
    ...lines.map((l) => `+${l}`),
  ].join("\n");
}

export function createUnifiedReplaceDiff(targetPath, oldStr, newStr) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const oldLines = String(oldStr ?? "").replace(/\r\n/g, "\n").split("\n");
  const newLines = String(newStr ?? "").replace(/\r\n/g, "\n").split("\n");
  if (oldLines.length > 0 && oldLines[oldLines.length - 1] === "") oldLines.pop();
  if (newLines.length > 0 && newLines[newLines.length - 1] === "") newLines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    `--- a/${norm}`,
    `+++ b/${norm}`,
    `@@ -1,${oldLines.length} +1,${newLines.length} @@`,
    ...oldLines.map((l) => `-${l}`),
    ...newLines.map((l) => `+${l}`),
  ].join("\n");
}
