/**
 * @file Codex rollout file discovery, pagination merging, and native zstd/JSONL streaming.
 * Uses only `host.fs.*` (`stat`, `listDir`, `forEachJsonlLine`, `decompressZstd`).
 */
import {
  basenameOf,
  bytesToUtf8Lines,
  dirnameOf,
  expandPath,
  filesVersionToken,
  joinPath,
  safeStat,
} from "./json-text.mjs";

export function findCodexRoot(host, rolloutPath, sourceLocation = null) {
  let current = dirnameOf(rolloutPath);
  let prev = null;
  while (current && current !== prev) {
    const base = basenameOf(current);
    if (base === "sessions" || base === "archived_sessions") {
      return dirnameOf(current);
    }
    if (base === ".codex") {
      return current;
    }
    prev = current;
    current = dirnameOf(current);
  }
  const expandedLocation = expandPath(host, sourceLocation);
  const st = safeStat(host, expandedLocation);
  if (st && st.exists) {
    return st.isDir ? expandedLocation : dirnameOf(expandedLocation);
  }
  return null;
}

export function resolveRolloutPath(host, rawPath, sourceLocation = null) {
  if (!rawPath) return null;
  const expanded = expandPath(host, rawPath);
  if (!expanded) return null;
  if (safeStat(host, expanded)?.isFile) return expanded;
  if (safeStat(host, `${expanded}.zst`)?.isFile) return `${expanded}.zst`;
  const baseName = basenameOf(expanded);
  const codexRoot = findCodexRoot(host, expanded, sourceLocation);
  if (codexRoot) {
    const archPath = joinPath(codexRoot, "archived_sessions", baseName);
    if (safeStat(host, archPath)?.isFile) return archPath;
    if (safeStat(host, `${archPath}.zst`)?.isFile) return `${archPath}.zst`;
  }
  return null;
}

export function readRolloutLines(host, filePath) {
  if (filePath.endsWith(".zst")) {
    const bytes = host.fs.decompressZstd(filePath);
    return bytesToUtf8Lines(bytes);
  }
  const lines = [];
  host.fs.forEachJsonlLine(filePath, (line) => {
    lines.push(line);
  });
  return lines;
}

export function mergeRolloutLines(host, filePaths) {
  if (!filePaths || filePaths.length === 0) return [];
  if (filePaths.length === 1) {
    return readRolloutLines(host, filePaths[0]).filter((l) => l.trim());
  }

  let accumulatedLines = [];
  for (let i = 0; i < filePaths.length; i += 1) {
    const lines = readRolloutLines(host, filePaths[i]).filter((l) => l.trim());
    if (lines.length === 0) continue;

    let historyBaseEndOrd = null;
    try {
      const first = JSON.parse(lines[0]);
      const hb = first.payload?.history_base ?? first.history_base;
      if (hb && Number.isInteger(hb.end_ordinal_exclusive)) {
        historyBaseEndOrd = hb.end_ordinal_exclusive;
      }
    } catch {}

    if (historyBaseEndOrd != null) {
      accumulatedLines = accumulatedLines.filter((line) => {
        try {
          const parsed = JSON.parse(line);
          const ord = parsed.ordinal ?? parsed.payload?.ordinal;
          return ord == null || ord < historyBaseEndOrd;
        } catch {
          return true;
        }
      });
    } else {
      let startOrd = null;
      try {
        const first = JSON.parse(lines[0]);
        startOrd = first.ordinal ?? first.payload?.ordinal;
      } catch {}
      if (startOrd === 0 && accumulatedLines.length > 0) {
        accumulatedLines = [];
      }
    }

    accumulatedLines.push(...lines);
  }

  return accumulatedLines;
}

export function readStableRolloutLines(host, filePaths, updatedAt = null, maxAttempts = 3) {
  let lastError = null;
  for (let attempt = 0; attempt < maxAttempts; attempt += 1) {
    const beforeToken = filesVersionToken(host, filePaths, updatedAt);
    try {
      const lines = mergeRolloutLines(host, filePaths);
      const afterToken = filesVersionToken(host, filePaths, updatedAt);
      if (beforeToken === afterToken) {
        return { lines, versionToken: afterToken };
      }
      lastError = new Error(`rollout file changed while reading: ${filePaths.join(", ")}`);
    } catch (err) {
      lastError = err;
    }
  }
  throw lastError ?? new Error(`failed to read rollout stably: ${filePaths.join(", ")}`);
}

let _sessionFilesCacheKey = null;
let _sessionFilesCache = null;

export function findSessionsRoot(rolloutPath) {
  let current = dirnameOf(rolloutPath);
  let prev = null;
  while (current && current !== prev) {
    if (basenameOf(current) === "sessions") {
      return current;
    }
    prev = current;
    current = dirnameOf(current);
  }
  return dirnameOf(rolloutPath);
}

export function getSessionFilesMap(host, sessionsDir, sourceLocation = null) {
  const cacheKey = `${sessionsDir}\0${sourceLocation ?? ""}`;
  if (_sessionFilesCache && _sessionFilesCacheKey === cacheKey) {
    return _sessionFilesCache;
  }
  const map = new Map();
  const walk = (dir, depth = 0) => {
    if (depth > 4) return;
    const st = safeStat(host, dir);
    if (!st || !st.isDir) return;
    let entries;
    try {
      entries = host.fs.listDir(dir);
    } catch {
      return;
    }
    for (const entry of entries) {
      const name = entry.name;
      const fullPath = entry.path;
      if (entry.isDir) {
        walk(fullPath, depth + 1);
      } else if (
        entry.isFile &&
        (name.endsWith(".jsonl") || name.endsWith(".jsonl.zst")) &&
        name.startsWith("rollout-")
      ) {
        const match = name.match(
          /^rollout-.*-([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})(?:_[^.]+)?\.jsonl(?:\.zst)?$/,
        );
        if (match) {
          const sId = match[1];
          if (!map.has(sId)) map.set(sId, []);
          map.get(sId).push(fullPath);
        }
      }
    }
  };
  walk(sessionsDir);
  const codexRoot = findCodexRoot(host, sessionsDir, sourceLocation);
  if (codexRoot) {
    const archDir = joinPath(codexRoot, "archived_sessions");
    if (safeStat(host, archDir)?.isDir && archDir !== sessionsDir) {
      walk(archDir, 0);
    }
  }
  for (const [, files] of map.entries()) {
    files.sort((a, b) => basenameOf(a).localeCompare(basenameOf(b)));
  }
  _sessionFilesCacheKey = cacheKey;
  _sessionFilesCache = map;
  return map;
}

export function rolloutFilesForSession(host, rolloutPath, sessionId, sourceLocation = null) {
  const expanded = resolveRolloutPath(host, rolloutPath, sourceLocation);
  if (!expanded || !safeStat(host, expanded)?.isFile) return [];
  if (sessionId) {
    const parentDir = dirnameOf(expanded);
    try {
      if (safeStat(host, parentDir)?.isDir) {
        const localMatches = [];
        for (const entry of host.fs.listDir(parentDir)) {
          if (
            entry.isFile &&
            entry.name.startsWith("rollout-") &&
            entry.name.includes(sessionId) &&
            (entry.name.endsWith(".jsonl") || entry.name.endsWith(".jsonl.zst"))
          ) {
            localMatches.push(entry.path);
          }
        }
        if (localMatches.length > 0) {
          localMatches.sort((a, b) => basenameOf(a).localeCompare(basenameOf(b)));
          return localMatches;
        }
      }
    } catch {}

    const sessionsRoot = findSessionsRoot(expanded);
    if (sessionsRoot) {
      const map = getSessionFilesMap(host, sessionsRoot, sourceLocation);
      const files = map.get(sessionId);
      if (files && files.length > 0) {
        return files;
      }
    }
  }
  return [expanded];
}
