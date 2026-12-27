import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { CONTENT_CARD_SCHEMA_VERSION, sha256 } from "../../lib/protocol.mjs";
import {
  expandPath,
  fileUriToProjectPath,
  getHomeDir,
  isAppDataPath,
  isInternalExecutionPath,
  isUuidDir,
  toPortableProjectPath,
} from "../../lib/paths.mjs";
import { queryAll, tableColumns } from "../../lib/sqlite.mjs";
import { findTranscriptFile } from "../../raw/transcript-parser.mjs";
import { isSyntheticWorkOrderText } from "../../domain/work-orders.mjs";

const STANDARD_FLAVORS = [
  "antigravity",
  "antigravity-cli",
  "antigravity-ide",
  "antigravity-acp",
];

export function detectClientFlavor(targetPath) {
  if (!targetPath) return "antigravity";
  const norm = targetPath.toLowerCase();
  if (norm.includes("antigravity-acp")) return "antigravity-acp";
  if (norm.includes("antigravity-cli")) return "antigravity-cli";
  if (norm.includes("antigravity-ide")) return "antigravity-ide";
  if (norm.includes("antigravity")) return "antigravity";
  return "antigravity-custom";
}

export function resolveCandidateRoots(startLocation) {
  const candidateRoots = new Set();
  const geminiDir = path.join(getHomeDir(), ".gemini");

  if (startLocation) {
    const resolved = path.resolve(expandPath(startLocation));
    if (existsSync(resolved)) {
      let baseDir = resolved;
      try {
        const stat = statSync(resolved);
        if (stat.isFile()) {
          baseDir = path.dirname(resolved);
        }
      } catch {}

      if (path.basename(baseDir) === "brain" || path.basename(baseDir) === "conversations") {
        baseDir = path.dirname(baseDir);
      }
      candidateRoots.add(baseDir);

      const parent = path.dirname(baseDir);
      for (const f of STANDARD_FLAVORS) {
        const full = path.join(parent, f);
        if (existsSync(full)) candidateRoots.add(full);
      }
      const grandParent = path.dirname(parent);
      for (const f of STANDARD_FLAVORS) {
        const full = path.join(grandParent, f);
        if (existsSync(full)) candidateRoots.add(full);
      }
    }
  } else {
    for (const f of STANDARD_FLAVORS) {
      const full = path.join(geminiDir, f);
      if (existsSync(full)) {
        candidateRoots.add(full);
      }
    }
  }

  return Array.from(candidateRoots);
}

export function discoverBrainDirs(startLocation) {
  const roots = resolveCandidateRoots(startLocation);
  const validBrainDirs = [];
  const seen = new Set();

  for (const root of roots) {
    const directBrain = path.join(root, "brain");
    const target = existsSync(directBrain) ? directBrain : root;
    if (!existsSync(target)) continue;
    try {
      const entries = readdirSync(target, { withFileTypes: true });
      if (entries.some((e) => e.isDirectory() && isUuidDir(e.name))) {
        const p = path.resolve(target);
        if (!seen.has(p)) {
          seen.add(p);
          validBrainDirs.push(target);
        }
      }
    } catch {}
  }

  if (validBrainDirs.length === 0 && startLocation) {
    const resolved = path.resolve(expandPath(startLocation));
    if (existsSync(resolved) && statSync(resolved).isDirectory()) {
      return [resolved];
    }
  }
  return validBrainDirs;
}

export function formatStatVersionToken(size, mtimeMs) {
  return sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${size}:${mtimeMs}`);
}

export function sessionVersionToken(locator, fallbackKey = null) {
  if (locator && existsSync(locator)) {
    const st = statSync(locator);
    return formatStatVersionToken(st.size, st.mtimeMs);
  }
  return sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0summary-${fallbackKey ?? "none"}`);
}

export function readConversationSummaryRows(sumDbPath) {
  if (!existsSync(sumDbPath)) return [];
  const cols = tableColumns(sumDbPath, "conversation_summaries");
  if (cols.size === 0) return [];
  const sql = cols.has("step_count")
    ? "SELECT conversation_id, title, last_modified_time, step_count FROM conversation_summaries;"
    : "SELECT conversation_id, title, last_modified_time FROM conversation_summaries;";
  return queryAll(sumDbPath, sql);
}

export function createSummaryStore(defaultLocation) {
  const cachedSummaryTitles = new Map();
  const loadedTitleRoots = new Set();
  const cachedSummaryWorkspaces = new Map();
  const loadedWorkspaceRoots = new Set();

  function loadTitles(startLocation = null) {
    const roots = resolveCandidateRoots(startLocation || expandPath(defaultLocation));
    for (const root of roots) {
      if (loadedTitleRoots.has(root)) continue;
      loadedTitleRoots.add(root);
      const sumDbPath = path.join(root, "conversation_summaries.db");
      if (!existsSync(sumDbPath)) continue;
      const rows = queryAll(sumDbPath, "SELECT conversation_id, title FROM conversation_summaries;");
      for (const row of rows) {
        if (row.conversation_id && row.title && !isSyntheticWorkOrderText(row.title)) {
          if (!cachedSummaryTitles.has(row.conversation_id)) {
            cachedSummaryTitles.set(row.conversation_id, row.title.trim());
          }
        }
      }
    }
    return cachedSummaryTitles;
  }

  function loadWorkspaces(startLocation = null) {
    const roots = resolveCandidateRoots(startLocation || expandPath(defaultLocation));
    for (const root of roots) {
      if (loadedWorkspaceRoots.has(root)) continue;
      loadedWorkspaceRoots.add(root);
      const sumDbPath = path.join(root, "conversation_summaries.db");
      if (!existsSync(sumDbPath)) continue;
      const rows = queryAll(sumDbPath, "SELECT conversation_id, workspace_uris FROM conversation_summaries;");
      for (const row of rows) {
        if (!row.conversation_id || cachedSummaryWorkspaces.has(row.conversation_id)) continue;
        let uris = row.workspace_uris;
        if (typeof uris === "string") {
          try {
            uris = JSON.parse(uris);
          } catch {
            uris = [uris];
          }
        }
        const first = Array.isArray(uris) ? uris.find((uri) => typeof uri === "string" && uri.trim()) : null;
        const resolved = fileUriToProjectPath(first);
        if (resolved && !isAppDataPath(resolved)) {
          cachedSummaryWorkspaces.set(row.conversation_id, resolved);
        }
      }
    }
    return cachedSummaryWorkspaces;
  }

  return {
    getSummaryTitle(externalId, startLocation = null) {
      if (!externalId) return null;
      return loadTitles(startLocation).get(externalId) || null;
    },
    getSummaryWorkspacePath(externalId, startLocation = null) {
      if (!externalId) return null;
      return loadWorkspaces(startLocation).get(externalId) || null;
    },
    resolveProjectPath(inferred, externalId, startLocation = null) {
      let resolved = null;
      if (inferred && !isAppDataPath(inferred) && !isInternalExecutionPath(inferred)) {
        resolved = inferred;
      } else {
        const fallback = loadWorkspaces(startLocation).get(externalId) || null;
        resolved = fallback || inferred || null;
      }
      return toPortableProjectPath(resolved);
    },
  };
}
