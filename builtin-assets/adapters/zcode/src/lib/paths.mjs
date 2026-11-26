import { homedir } from "node:os";
import path from "node:path";

export const INTERNAL_EXECUTION_SEGMENTS = [
  "agent-executions",
  "agent-runs",
  "agent-runtimes",
  "smoke_workspace",
  ".system_generated",
  "test-scratch",
];

export function isInternalExecutionPath(targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  return INTERNAL_EXECUTION_SEGMENTS.some((seg) => padded.includes(`/${seg}/`));
}

export function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
}
