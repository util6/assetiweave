/**
 * @file Codex `state_5.sqlite` read-only queries via `host.sqlite`.
 * Zero `node:*` imports, zero `sqlite3` CLI fallbacks.
 */
import { parseSubagentSpawn, rowIsSubagent } from "./subagents.mjs";
import { basenameOf, expandPath, filesVersionToken, joinPath, safeStat } from "./rollout/json-text.mjs";
import { resolveRolloutPath, rolloutFilesForSession } from "./rollout/files.mjs";

function quoteIdent(name) {
  return `"${String(name).replaceAll('"', '""')}"`;
}

function pick(columns, candidates) {
  const lower = new Map(columns.map((c) => [String(c).toLowerCase(), c]));
  for (const name of candidates) {
    const found = lower.get(name.toLowerCase());
    if (found) return found;
  }
  return null;
}

function tableExists(host, dbPath, tableName) {
  try {
    const rows = host.sqlite.query(
      dbPath,
      "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?",
      [tableName],
    );
    return rows.length > 0;
  } catch {
    return false;
  }
}

export function resolveStateDbPath(host, sourceLocation) {
  const location = expandPath(host, sourceLocation);
  if (!location) return null;
  const st = safeStat(host, location);
  if (!st || !st.exists) return null;
  const dbPath = st.isDir ? joinPath(location, "state_5.sqlite") : location;
  return safeStat(host, dbPath)?.isFile ? dbPath : null;
}

export function sessionRows(host, {
  sourceLocation = null,
  sessionId = null,
  includeTitle = true,
  includeSubagents = false,
  claimedNativeIds = null,
} = {}) {
  const dbPath = resolveStateDbPath(host, sourceLocation);
  if (!dbPath) return [];
  if (!tableExists(host, dbPath, "threads")) return [];

  host.progress({
    stage: "scan",
    operation: "inspect_sqlite_schema",
    path: `${basenameOf(dbPath)}: PRAGMA table_info(threads)`,
  });
  const columns = host.sqlite.query(dbPath, "PRAGMA table_info(threads)").map((row) => row.name);
  const idCol = pick(columns, ["id", "thread_id", "session_id"]);
  const rolloutCol = pick(columns, ["rollout_path", "path", "file_path", "jsonl_path"]);
  if (!idCol || !rolloutCol) return [];

  const titleCol = pick(columns, ["title", "name"]);
  const updatedCol = pick(columns, ["updated_at", "last_updated_at", "mtime", "created_at"]);
  const threadSourceCol = pick(columns, ["thread_source"]);
  const sourceCol = pick(columns, ["source"]);
  const cwdCol = pick(columns, ["cwd", "working_directory", "workdir", "directory"]);
  const modelCol = pick(columns, ["model", "model_name"]);
  const titleProjection = includeTitle && titleCol ? quoteIdent(titleCol) : "NULL";

  const isSubagentExpr = threadSourceCol && sourceCol
    ? `((${quoteIdent(threadSourceCol)} = 'subagent') OR (${quoteIdent(sourceCol)} LIKE '%"subagent"%'))`
    : threadSourceCol
      ? `(${quoteIdent(threadSourceCol)} = 'subagent')`
      : sourceCol
        ? `(${quoteIdent(sourceCol)} LIKE '%"subagent"%')`
        : "0";

  const filters = [];
  const params = [];
  if (!includeSubagents && (threadSourceCol || sourceCol)) {
    filters.push(`NOT (${isSubagentExpr})`);
  }
  if (cwdCol) {
    filters.push(
      `NOT (${quoteIdent(cwdCol)} LIKE '%agent-executions%' OR ${quoteIdent(cwdCol)} LIKE '%agent-runs%' OR ${quoteIdent(cwdCol)} LIKE '%.assetiweave%' OR ${quoteIdent(cwdCol)} LIKE '%/execution-scratch/%' OR ${quoteIdent(cwdCol)} LIKE '%/assetiweave-probe/%' OR ${quoteIdent(cwdCol)} LIKE '%/probe/%')`,
    );
  }
  if (sessionId != null) {
    filters.push(`${quoteIdent(idCol)} = ?`);
    params.push(String(sessionId));
  }
  if (claimedNativeIds && claimedNativeIds.size > 0) {
    const claimed = [...claimedNativeIds].map((v) => String(v));
    const placeholders = claimed.map(() => "?").join(", ");
    filters.push(`${quoteIdent(idCol)} NOT IN (${placeholders})`);
    params.push(...claimed);
  }

  const whereClause = filters.length > 0 ? ` WHERE ${filters.join(" AND ")}` : "";
  const orderClause = sessionId == null ? " ORDER BY rowid DESC" : "";
  const sql = `SELECT ${quoteIdent(idCol)} AS id, ${quoteIdent(rolloutCol)} AS rollout_path, ${titleProjection} AS title, ${updatedCol ? quoteIdent(updatedCol) : "NULL"} AS updated_at, ${cwdCol ? quoteIdent(cwdCol) : "NULL"} AS cwd, ${modelCol ? quoteIdent(modelCol) : "NULL"} AS model, ${sourceCol ? quoteIdent(sourceCol) : "NULL"} AS source, ${threadSourceCol ? quoteIdent(threadSourceCol) : "NULL"} AS thread_source, ${isSubagentExpr} AS is_subagent FROM threads${whereClause}${orderClause}`;
  host.progress({
    stage: "scan",
    operation: "query_sqlite_threads",
    path: `${basenameOf(dbPath)}: ${sql.length > 70 ? `${sql.slice(0, 70)}...` : sql}`,
  });
  return host.sqlite.query(dbPath, sql, params).map((row) => ({
    ...row,
    rollout_path: expandPath(host, row.rollout_path),
  }));
}

export function listSessions(host, sourceLocation = null, options = {}) {
  return sessionRows(host, {
    sourceLocation,
    includeTitle: false,
    includeSubagents: true,
    claimedNativeIds: options.claimedNativeIds ?? null,
  }).flatMap((row) => {
    if (host.path.isInternalExecutionPath(row.cwd)) return [];
    const externalId = String(row.id);
    const updatedAt = row.updated_at == null ? null : String(row.updated_at);
    const resolvedPath = resolveRolloutPath(host, row.rollout_path, sourceLocation);
    if (!resolvedPath || !safeStat(host, resolvedPath)?.isFile) {
      if (!rowIsSubagent(row)) return [];
      return [{
        external_id: externalId,
        updated_at: updatedAt,
        source_locator: null,
        version_token: filesVersionToken(host, [], updatedAt),
        is_subagent: true,
      }];
    }
    const files = rolloutFilesForSession(host, resolvedPath, externalId, sourceLocation);
    if (!files.length) {
      if (!rowIsSubagent(row)) return [];
      return [{
        external_id: externalId,
        updated_at: updatedAt,
        source_locator: null,
        version_token: filesVersionToken(host, [], updatedAt),
        is_subagent: true,
      }];
    }
    return [{
      external_id: externalId,
      updated_at: updatedAt,
      source_locator: files.length > 1 ? files[files.length - 1] : resolvedPath,
      version_token: filesVersionToken(host, files, row.updated_at),
      ...(rowIsSubagent(row) ? { is_subagent: true } : {}),
    }];
  });
}

export function loadThreadSpawnEdges(host, dbPath) {
  if (!dbPath || !safeStat(host, dbPath)?.isFile || !tableExists(host, dbPath, "thread_spawn_edges")) {
    return new Map();
  }
  const columns = host.sqlite.query(dbPath, "PRAGMA table_info(thread_spawn_edges)").map((row) => row.name);
  const parentCol = pick(columns, ["parent_thread_id", "parent_id", "parent"]);
  const childCol = pick(columns, ["child_thread_id", "child_id", "child"]);
  if (!parentCol || !childCol) return new Map();
  try {
    const rows = host.sqlite.query(
      dbPath,
      `SELECT ${quoteIdent(parentCol)} AS parent_id, ${quoteIdent(childCol)} AS child_id FROM thread_spawn_edges`,
    );
    return new Map(
      rows
        .filter((row) => row.parent_id != null && row.child_id != null)
        .map((row) => [String(row.child_id), String(row.parent_id)]),
    );
  } catch {
    return new Map();
  }
}

export function buildThreadHierarchy(host, rows, dbPath) {
  const rowById = new Map(rows.map((row) => [String(row.id), row]));
  const parentByChild = new Map(loadThreadSpawnEdges(host, dbPath));
  for (const row of rows) {
    const childId = String(row.id);
    if (parentByChild.has(childId)) continue;
    const spawn = parseSubagentSpawn(row.source);
    const parentId = spawn?.parent_thread_id ?? spawn?.parent_id;
    if (parentId != null && String(parentId).trim()) parentByChild.set(childId, String(parentId));
  }
  const childrenByParent = new Map();
  for (const [childId, parentId] of parentByChild) {
    if (!rowById.has(parentId)) continue;
    const list = childrenByParent.get(parentId) ?? [];
    list.push(rowById.get(childId));
    childrenByParent.set(parentId, list);
  }
  return { rowById, parentByChild, childrenByParent };
}
