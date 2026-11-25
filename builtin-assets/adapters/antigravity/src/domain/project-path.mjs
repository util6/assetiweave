import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { findGitRoot, isAppDataPath, isInternalExecutionPath } from "../lib/paths.mjs";

function isInternalArtifactPath(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const norm = candidate.replace(/\\/g, "/").toLowerCase();
  return (
    norm.includes("/.system_generated/")
    || /\/providers\/antigravity\/[^/]+\/antigravity-acp(?:\/|$)/.test(norm)
  );
}

export function inferProjectPathFromToolCalls(toolCalls) {
  if (!Array.isArray(toolCalls)) return null;
  for (const call of toolCalls) {
    const args = call?.args;
    if (!args || typeof args !== "object") continue;
    for (const key of [
      "Cwd", "cwd",
      "DirectoryPath", "directoryPath",
      "SearchPath", "searchPath",
      "TargetFile", "targetFile",
      "AbsolutePath", "absolutePath",
      "Path", "path",
    ]) {
      const raw = args[key];
      const value = typeof raw === "string" ? raw.replace(/^"|"$/g, "") : null;
      if (value && value.startsWith("/") && !isAppDataPath(value) && !isInternalArtifactPath(value)) {
        let dir = value;
        try {
          if (existsSync(value)) {
            dir = statSync(value).isDirectory() ? value : path.dirname(value);
          } else if (path.extname(value) || /[\/\\][^.\/\\]+\.[A-Za-z0-9_-]+$/.test(value)) {
            dir = path.dirname(value);
          }
        } catch {
          dir = path.dirname(value);
        }
        const gitRoot = findGitRoot(dir);
        if (gitRoot) return gitRoot;
        if (!isAppDataPath(dir) && !isInternalArtifactPath(dir)) return dir;
      }
    }
  }
  return null;
}

export function inferProjectPathFromTranscriptSteps(steps) {
  if (!Array.isArray(steps)) return null;
  for (const step of steps) {
    const content = typeof step?.content === "string" ? step.content : "";
    if (!content) continue;

    const cwdMatch = content.match(/Command Working Directory:\s*([^\r\n<]+)/i);
    if (cwdMatch) {
      const candidate = cwdMatch[1].trim();
      if (candidate.startsWith("/") && !isAppDataPath(candidate) && !isInternalExecutionPath(candidate)) {
        const gitRoot = findGitRoot(candidate);
        return gitRoot || candidate;
      }
    }

    const wsMatch = content.match(/Active Workspaces:\s*[\r\n]+(?:-\s*([^\r\n<]+))/i);
    if (wsMatch) {
      const candidate = wsMatch[1].trim();
      if (candidate.startsWith("/") && !isAppDataPath(candidate) && !isInternalExecutionPath(candidate)) {
        const gitRoot = findGitRoot(candidate);
        return gitRoot || candidate;
      }
    }

    const fileMatches = content.matchAll(/^-\s*(\/(?:Users|home|root|[a-zA-Z]:\\)[^\r\n\t ]+)/gm);
    for (const fm of fileMatches) {
      const filePath = fm[1].trim();
      if (filePath && !isAppDataPath(filePath) && !isInternalExecutionPath(filePath)) {
        const gitRoot = findGitRoot(path.dirname(filePath));
        if (gitRoot) return gitRoot;
      }
    }
  }
  return null;
}

export function inferProjectPath(turns) {
  for (const turn of turns) {
    for (const part of turn.parts) {
      if (part.cwd?.trim()) return part.cwd;
    }
  }
  return null;
}
