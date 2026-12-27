import { existsSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

export const INTERNAL_RUNTIME_DIR_SEGMENTS = [
  "/agent-executions/",
  "/agent-runs/",
  "/agent-runtimes/",
  "/smoke_workspace/",
  "/.system_generated/",
  "/test-scratch/",
  "/execution-scratch/",
  "/assetiweave-probe/",
];

/**
 * A bare `probe` segment is a plausible user project name, so it only counts as internal when a
 * child segment follows it (`<cache>/probe/<pid>-<seq>`).
 */
export function hasProbeChildSegment(padded) {
  const index = padded.indexOf("/probe/");
  return index >= 0 && index + "/probe/".length < padded.length;
}

const APP_DATA_DIR_SEGMENTS = [
  "/.assetiweave/",
  "/library/application support/assetiweave/",
  "/.gemini/",
  "/.codebuddy/",
  "/.claude/",
  "/.codex/",
];

export function getHomeDir() {
  if (process.platform === "win32") {
    return process.env.USERPROFILE || homedir();
  }
  return process.env.HOME || homedir();
}

export function expandPath(value) {
  if (!value) return value;
  if (Array.isArray(value)) return value[0] ? expandPath(value[0]) : null;
  if (typeof value !== "string") return String(value);
  const home = getHomeDir();
  if (value === "~") return home;
  if (value.startsWith("~/")) return path.join(home, value.slice(2));
  return value;
}

export function isUuidDir(name) {
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(String(name ?? ""));
}

export function findGitRoot(startDir) {
  if (!startDir || typeof startDir !== "string") return null;
  try {
    let current = path.resolve(startDir);
    const root = path.parse(current).root;
    while (current && current !== root) {
      if (existsSync(path.join(current, ".git"))) {
        return current;
      }
      const parent = path.dirname(current);
      if (parent === current) break;
      current = parent;
    }
  } catch {}
  return null;
}

export function isInternalExecutionPath(cwd) {
  if (!cwd || typeof cwd !== "string") return false;
  const norm = cwd.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  return (
    INTERNAL_RUNTIME_DIR_SEGMENTS.some((segment) => padded.includes(segment)) ||
    hasProbeChildSegment(padded) ||
    norm.includes("/mock_")
  );
}

export function isAppDataPath(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const norm = candidate.replace(/\\/g, "/").toLowerCase();
  const trimmed = norm.replace(/\/+$/, "");
  return (
    APP_DATA_DIR_SEGMENTS.some((segment) => norm.includes(segment)) ||
    trimmed.endsWith("/.assetiweave")
  );
}

export function fileUriToProjectPath(uri) {
  if (!uri || typeof uri !== "string") return null;
  const trimmed = uri.trim();
  if (!trimmed.startsWith("file://")) {
    if (trimmed.startsWith("/") || /^[A-Za-z]:[\\/]/.test(trimmed)) return trimmed;
    return null;
  }
  let rest = trimmed.slice("file://".length);
  if (/^localhost\//i.test(rest)) {
    rest = rest.slice("localhost".length);
  } else if (!rest.startsWith("/")) {
    const slash = rest.indexOf("/");
    rest = slash >= 0 ? rest.slice(slash) : `/${rest}`;
  }
  let decoded = rest;
  try {
    decoded = decodeURIComponent(rest);
  } catch {}
  if (/^\/[A-Za-z]:[\\/]/.test(decoded)) {
    return decoded.slice(1);
  }
  return decoded;
}

export function toPortableProjectPath(p) {
  if (!p || typeof p !== "string") return null;
  const trimmed = p.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("~/") || trimmed.startsWith("@")) return trimmed;
  const home = getHomeDir();
  if (trimmed === home) return "~";
  const homePrefix = home.endsWith("/") || home.endsWith("\\") ? home : home + path.sep;
  if (trimmed.startsWith(homePrefix)) {
    const rel = trimmed.slice(homePrefix.length).replace(/\\/g, "/");
    return `~/${rel}`;
  }
  return trimmed.replace(/\\/g, "/");
}

export function isDefaultNativeScope(source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  const home = path.resolve(getHomeDir());
  let resolved = path.resolve(expandPath(rawLocation));
  const base = path.basename(resolved);
  if (base === "brain" || base === "conversations") {
    resolved = path.dirname(resolved);
  }
  const geminiRoot = path.join(home, ".gemini");
  return (
    resolved === geminiRoot ||
    resolved === path.join(geminiRoot, "antigravity") ||
    resolved === path.join(geminiRoot, "antigravity-cli") ||
    resolved === path.join(geminiRoot, "antigravity-ide") ||
    resolved === path.join(geminiRoot, "antigravity-acp")
  );
}
