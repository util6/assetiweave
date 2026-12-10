import { homedir } from "node:os";
import path from "node:path";

export function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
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
