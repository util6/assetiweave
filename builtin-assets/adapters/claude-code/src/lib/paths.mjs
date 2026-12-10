/**
 * @file 文件路径展开、JSONL 遍历与内部执行目录判定
 */
import { existsSync, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

export function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
}

export function isSubagentSessionPath(filePath) {
  if (!filePath) return false;
  const norm = filePath.replace(/\\/g, "/").toLowerCase();
  return (
    norm.includes("/subagents/") ||
    norm.includes("/subagent/") ||
    norm.includes(".subagent.") ||
    norm.endsWith(".subagent.jsonl")
  );
}

export function collectJsonlFiles(root) {
  if (!existsSync(root)) return [];
  if (statSync(root).isFile()) return root.endsWith(".jsonl") ? [root] : [];
  const files = [];
  const stack = [root];
  while (stack.length) {
    const dir = stack.pop();
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const fullPath = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(fullPath);
      } else if (entry.isFile() && entry.name.endsWith(".jsonl")) {
        files.push(fullPath);
      }
    }
  }
  return files;
}

export function isInternalExecutionPath(cwd) {
  if (!cwd || typeof cwd !== "string") return false;
  const norm = cwd.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  return (
    norm.includes("/agent-executions/") ||
    norm.includes("/agent-runs/") ||
    norm.includes("/.assetiweave/") ||
    norm.includes("agent-executions") ||
    norm.includes("agent-runs") ||
    norm.includes(".assetiweave") ||
    padded.includes("/execution-scratch/") ||
    padded.includes("/assetiweave-probe/") ||
    // A bare `probe` segment is a plausible user project name, so it only counts as internal
    // when a child segment follows it (`<cache>/probe/<pid>-<seq>`).
    hasProbeChildSegment(padded)
  );
}

/** True when `/probe/` is followed by at least one further path segment. */
function hasProbeChildSegment(padded) {
  const index = padded.indexOf("/probe/");
  return index >= 0 && index + "/probe/".length < padded.length;
}
