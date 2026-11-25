import { homedir } from "node:os";
import path from "node:path";

/**
 * 将用户路径中的 `~` 符号展开为当前操作系统的真实 Home 绝对路径
 * @param {string} value - 待转换的路径字符串
 * @returns {string} 展开后的绝对路径
 */
export function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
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
