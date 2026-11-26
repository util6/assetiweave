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

export function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
}

export function isInternalExecutionDirName(dirName) {
  if (!dirName || typeof dirName !== "string") return false;
  const norm = dirName.toLowerCase();
  return INTERNAL_EXECUTION_SEGMENTS.some((seg) =>
    norm === seg || norm.includes(`-${seg}-`) || norm.endsWith(`-${seg}`),
  );
}

export function isInternalExecutionPath(targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  if (INTERNAL_EXECUTION_SEGMENTS.some((seg) => padded.includes(`/${seg}/`))) {
    return true;
  }
  return norm.split("/").some((part) => isInternalExecutionDirName(part));
}
