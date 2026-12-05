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
  return (
    norm.includes("/agent-executions/") ||
    norm.includes("/agent-runs/") ||
    norm.includes("/.assetiweave/") ||
    norm.includes("agent-executions") ||
    norm.includes("agent-runs") ||
    norm.includes(".assetiweave")
  );
}
