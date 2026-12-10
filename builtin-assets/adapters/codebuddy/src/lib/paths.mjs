import { homedir } from "node:os";
import path from "node:path";

// Deliberately without a bare `probe`: this list is matched against directory *names*, so a
// user project called `probe` / `my-probe` / `probe-x` would be swallowed whole. The probe
// workspace is matched by path segment instead, in `isInternalExecutionPath`.
export const INTERNAL_EXECUTION_SEGMENTS = [
  "agent-executions",
  "agent-runs",
  "agent-runtimes",
  "smoke_workspace",
  ".system_generated",
  "test-scratch",
  "execution-scratch",
  "assetiweave-probe",
];

/** True when `/probe/` is followed by at least one further path segment. */
function hasProbeChildSegment(padded) {
  const index = padded.indexOf("/probe/");
  return index >= 0 && index + "/probe/".length < padded.length;
}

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
  if (
    INTERNAL_EXECUTION_SEGMENTS.some((seg) => padded.includes(`/${seg}/`)) ||
    hasProbeChildSegment(padded)
  ) {
    return true;
  }
  return norm.split("/").some((part) => isInternalExecutionDirName(part));
}
