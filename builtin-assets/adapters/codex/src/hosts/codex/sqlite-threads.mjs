import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import { emitProgress, filesVersionToken } from "../../lib/protocol.mjs";
import { pick, quoteIdent, quoteSqlString, sqliteJson, tableExists } from "../../lib/sqlite.mjs";
import { parseSubagentSpawn, rowIsSubagent } from "../../domain/subagents.mjs";
import { resolveRolloutPath, rolloutFilesForSession } from "../../raw/rollout-files.mjs";

export function resolveStateDbPath(sourceLocation) {
  const location = expandPath(sourceLocation);
  if (!location) return null;
  let dbPath = location;
  try {
    if (existsSync(location) && statSync(location).isDirectory()) {
      dbPath = path.join(location, "state_5.sqlite");
    }
  } catch {
    return null;
  }
  return existsSync(dbPath) ? dbPath : null;
}

/**
 * 查询 Codex 的 SQLite 数据库 (`state_5.sqlite`) 表中的 `threads` 基础会话元数据列表
 * @returns {Array<object>} 查到的 Session 数据库元数据行对象列表
 */
export function sessionRows({
  sourceLocation = null,
  sessionId = null,
  includeTitle = true,
  includeSubagents = false,
  claimedNativeIds = null,
} = {}) {
  const dbPath = resolveStateDbPath(sourceLocation);
  if (!dbPath) return [];
  emitProgress({
    stage: "scan",
    operation: "inspect_sqlite_schema",
    path: `${path.basename(dbPath)}: PRAGMA table_info(threads)`,
  });
  const columns = sqliteJson(dbPath, "PRAGMA table_info(threads)").map((row) => row.name);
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
  if (!includeSubagents && (threadSourceCol || sourceCol)) {
    filters.push(`NOT (${isSubagentExpr})`);
  }
  if (cwdCol) {
    // `%probe%` would drop threads from any user project whose name contains "probe", so the
    // probe workspace is matched as a real path segment with a child directory after it.
    filters.push(
      `NOT (${quoteIdent(cwdCol)} LIKE '%agent-executions%' OR ${quoteIdent(cwdCol)} LIKE '%agent-runs%' OR ${quoteIdent(cwdCol)} LIKE '%.assetiweave%' OR ${quoteIdent(cwdCol)} LIKE '%/execution-scratch/%' OR ${quoteIdent(cwdCol)} LIKE '%/assetiweave-probe/%' OR ${quoteIdent(cwdCol)} LIKE '%/probe/%')`,
    );
  }
  if (sessionId != null) {
    filters.push(`${quoteIdent(idCol)} = ${quoteSqlString(sessionId)}`);
  }
  if (claimedNativeIds && claimedNativeIds.size > 0) {
    const claimed = [...claimedNativeIds].map((value) => quoteSqlString(String(value))).join(", ");
    filters.push(`${quoteIdent(idCol)} NOT IN (${claimed})`);
  }

  const whereClause = filters.length > 0 ? ` WHERE ${filters.join(" AND ")}` : "";
  const orderClause = sessionId == null ? " ORDER BY rowid DESC" : "";
  const sql = `SELECT ${quoteIdent(idCol)} AS id, ${quoteIdent(rolloutCol)} AS rollout_path, ${titleProjection} AS title, ${updatedCol ? quoteIdent(updatedCol) : "NULL"} AS updated_at, ${cwdCol ? quoteIdent(cwdCol) : "NULL"} AS cwd, ${modelCol ? quoteIdent(modelCol) : "NULL"} AS model, ${sourceCol ? quoteIdent(sourceCol) : "NULL"} AS source, ${threadSourceCol ? quoteIdent(threadSourceCol) : "NULL"} AS thread_source, ${isSubagentExpr} AS is_subagent FROM threads${whereClause}${orderClause}`;
  emitProgress({
    stage: "scan",
    operation: "query_sqlite_threads",
    path: `${path.basename(dbPath)}: ${sql.length > 70 ? sql.slice(0, 70) + "..." : sql}`,
  });
  return sqliteJson(dbPath, sql).map((row) => ({ ...row, rollout_path: expandPath(row.rollout_path) }));
}

/**
 * 【会话列举入口】：供 Rust 侧 `list_sessions`IPC 方法调用，快速提取轻量会话描述符列表
 * @param {string|null} [sourceLocation=null] - 数据源路径
 * @returns {Array<object>} 包含 external_id, updated_at, source_locator, version_token 的描述符列表
 */
export function listSessions(sourceLocation = null, options = {}) {
  // 子代理线程也必须出现在描述符里：增量同步靠这份集合给缺失会话打 missing，
  // 漏掉隐藏子会话会让它们每轮都被误判为“源已消失”而删除。
  return sessionRows({
    sourceLocation,
    includeTitle: false,
    includeSubagents: true,
    claimedNativeIds: options.claimedNativeIds ?? null,
  }).flatMap((row) => {
    if (isInternalExecutionPath(row.cwd)) return [];
    const externalId = String(row.id);
    const updatedAt = row.updated_at == null ? null : String(row.updated_at);
    const resolvedPath = resolveRolloutPath(row.rollout_path, sourceLocation);
    if (!resolvedPath || !existsSync(resolvedPath)) {
      // 壳子会话：rollout 已被宿主清理，但仍保留线程描述符，避免被 missing 对账误杀。
      if (!rowIsSubagent(row)) return [];
      return [{
        external_id: externalId,
        updated_at: updatedAt,
        source_locator: null,
        version_token: appendPolicyFingerprint(filesVersionToken([], updatedAt)),
      }];
    }
    const files = rolloutFilesForSession(resolvedPath, externalId, sourceLocation);
    if (!files.length) {
      if (!rowIsSubagent(row)) return [];
      return [{
        external_id: externalId,
        updated_at: updatedAt,
        source_locator: null,
        version_token: appendPolicyFingerprint(filesVersionToken([], updatedAt)),
      }];
    }
    return [{
      external_id: externalId,
      updated_at: updatedAt,
      source_locator: files.length > 1 ? files[files.length - 1] : resolvedPath,
      version_token: appendPolicyFingerprint(filesVersionToken(files, row.updated_at)),
    }];
  });
}

/**
 * 读取 Codex 的确定性父子边表 `thread_spawn_edges(parent_thread_id, child_thread_id)`。
 * 该表可能不存在或被宿主升级移除，此时返回空 Map 并回退到 `source` JSON。
 * @param {string} dbPath - state_5.sqlite 路径
 * @returns {Map<string, string>} child_thread_id -> parent_thread_id
 */
export function loadThreadSpawnEdges(dbPath) {
  if (!dbPath || !existsSync(dbPath) || !tableExists(dbPath, "thread_spawn_edges")) return new Map();
  const columns = sqliteJson(dbPath, "PRAGMA table_info(thread_spawn_edges)").map((row) => row.name);
  const parentCol = pick(columns, ["parent_thread_id", "parent_id", "parent"]);
  const childCol = pick(columns, ["child_thread_id", "child_id", "child"]);
  if (!parentCol || !childCol) return new Map();
  try {
    const rows = sqliteJson(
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

/**
 * 建立线程父子关系：优先 `thread_spawn_edges`，缺失时回退到 `source` JSON 的
 * `thread_spawn.parent_thread_id` / `parent_id`。
 * @param {object[]} rows - threads 行（含子代理）
 * @param {string} dbPath - state_5.sqlite 路径
 * @returns {{ rowById: Map<string, object>, parentByChild: Map<string, string>, childrenByParent: Map<string, object[]> }}
 */
export function buildThreadHierarchy(rows, dbPath) {
  const rowById = new Map(rows.map((row) => [String(row.id), row]));
  const parentByChild = new Map(loadThreadSpawnEdges(dbPath));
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
