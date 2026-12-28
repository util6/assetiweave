/**
 * @file Codex rollout file discovery, pagination merging, and native zstd/JSONL streaming.
 * Uses only `host.fs.*` (`stat`, `listDir`, `forEachJsonlLine`, `decompressZstd`).
 */
import {
  basenameOf,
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
  const lines = [];
  host.fs.forEachJsonlLine(filePath, (line) => {
    if (line.trim()) lines.push(line);
  });
  return lines;
}

function readFirstRolloutHeader(host, filePath) {
  let header = null;
  host.fs.forEachJsonlLine(filePath, (line) => {
    if (!line.trim()) return;
    try {
      const first = JSON.parse(line);
      const hb = first.payload?.history_base ?? first.history_base;
      const historyBaseEndOrd = hb && Number.isInteger(hb.end_ordinal_exclusive)
        ? hb.end_ordinal_exclusive
        : null;
      const startOrd = first.ordinal ?? first.payload?.ordinal ?? null;
      header = { historyBaseEndOrd, startOrd };
    } catch {}
    return false;
  });
  return header;
}

/**
 * O(L) single-pass merged streaming reader for paginated Codex `.jsonl` / `.jsonl.zst` rollouts.
 * Computes effective starting slice and per-slice ordinal upper bounds from each slice header
 * first (reading 1 line per slice with early stop), then streams each active slice once.
 */
export function forEachMergedRolloutLine(host, filePaths, onLine) {
  if (!filePaths || filePaths.length === 0) return;
  if (filePaths.length === 1) {
    host.fs.forEachJsonlLine(filePaths[0], (line) => {
      if (line.trim()) onLine(line);
    });
    return;
  }

  const headers = filePaths.map((fp) => readFirstRolloutHeader(host, fp));
  let startIndex = 0;
  for (let i = headers.length - 1; i >= 1; i -= 1) {
    const h = headers[i];
    if (h && h.historyBaseEndOrd == null && h.startOrd === 0) {
      startIndex = i;
      break;
    }
  }

  // Backward pass: compute the tightest exclusive ordinal upper bound for each prior slice.
  const maxOrdExclusive = new Array(filePaths.length).fill(null);
  let runningCap = null;
  for (let i = filePaths.length - 1; i >= startIndex; i -= 1) {
    maxOrdExclusive[i] = runningCap;
    const h = headers[i];
    if (h && h.historyBaseEndOrd != null) {
      runningCap = runningCap == null ? h.historyBaseEndOrd : Math.min(runningCap, h.historyBaseEndOrd);
    }
  }

  for (let i = startIndex; i < filePaths.length; i += 1) {
    const cap = maxOrdExclusive[i];
    host.fs.forEachJsonlLine(filePaths[i], (line) => {
      if (!line.trim()) return;
      if (cap != null) {
        try {
          const parsed = JSON.parse(line);
          const ord = parsed.ordinal ?? parsed.payload?.ordinal;
          if (ord != null && ord >= cap) return;
        } catch {}
      }
      onLine(line);
    });
  }
}

export function mergeRolloutLines(host, filePaths) {
  const out = [];
  forEachMergedRolloutLine(host, filePaths, (line) => {
    out.push(line);
  });
  return out;
}

export function streamStableRollout(host, filePaths, updatedAt, parseStreamFn, maxAttempts = 3) {
  let lastError = null;
  for (let attempt = 0; attempt < maxAttempts; attempt += 1) {
    const beforeToken = filesVersionToken(host, filePaths, updatedAt);
    try {
      const parsed = parseStreamFn((onLine) => forEachMergedRolloutLine(host, filePaths, onLine));
      const afterToken = filesVersionToken(host, filePaths, updatedAt);
      if (beforeToken === afterToken) {
        return { parsed, versionToken: afterToken };
      }
      lastError = new Error(`rollout file changed while reading: ${filePaths.join(", ")}`);
    } catch (err) {
      lastError = err;
    }
  }
  throw lastError ?? new Error(`failed to read rollout stably: ${filePaths.join(", ")}`);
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

const _parentDirCache = new Map();

function listParentRollouts(host, parentDir) {
  const st = safeStat(host, parentDir);
  if (!st || !st.isDir) return [];
  const cacheKey = `${parentDir}\0${st.mtimeMs ?? 0}`;
  if (_parentDirCache.has(cacheKey)) return _parentDirCache.get(cacheKey);
  let entries;
  try {
    entries = host.fs.listDir(parentDir) || [];
  } catch {
    return [];
  }
  const bySession = new Map();
  for (const entry of entries) {
    if (
      entry.isFile &&
      entry.name.startsWith("rollout-") &&
      (entry.name.endsWith(".jsonl") || entry.name.endsWith(".jsonl.zst"))
    ) {
      const match = entry.name.match(
        /^rollout-.*-([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})(?:_[^.]+)?\.jsonl(?:\.zst)?$/,
      );
      if (match) {
        const sId = match[1];
        const list = bySession.get(sId) ?? [];
        list.push(entry.path);
        bySession.set(sId, list);
      }
    }
  }
  for (const list of bySession.values()) {
    list.sort((a, b) => basenameOf(a).localeCompare(basenameOf(b)));
  }
  _parentDirCache.set(cacheKey, bySession);
  return bySession;
}

export function rolloutFilesForSession(host, rolloutPath, sessionId, sourceLocation = null) {
  const expanded = resolveRolloutPath(host, rolloutPath, sourceLocation);
  if (!expanded || !safeStat(host, expanded)?.isFile) return [];
  if (sessionId) {
    const parentDir = dirnameOf(expanded);
    const localIndex = listParentRollouts(host, parentDir);
    if (localIndex instanceof Map) {
      const localMatches = localIndex.get(sessionId);
      if (localMatches && localMatches.length > 0) {
        return localMatches;
      }
    }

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
