import { existsSync } from "node:fs";
import { expandPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import { sessionVersionToken } from "../../lib/protocol.mjs";
import { pick, quoteIdent, sqliteJson, sqlString } from "../../lib/sqlite.mjs";

export function sessionQueryContext(dbPath) {
  const sessionColumns = sqliteJson(dbPath, "PRAGMA table_info(session)").map((row) => row.name);
  const messageColumns = sqliteJson(dbPath, "PRAGMA table_info(message)").map((row) => row.name);
  const partColumns = sqliteJson(dbPath, "PRAGMA table_info(part)").map((row) => row.name);
  const idCol = pick(sessionColumns, ["id", "session_id"]);
  const messageSessionCol = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!idCol || !messageColumns.length || !partColumns.length || !messageSessionCol) return null;
  const messageIdCol = pick(messageColumns, ["id", "message_id"]);
  const partSessionCol = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partMessageCol = pick(partColumns, ["message_id", "messageID", "message"]);
  return {
    messageColumns,
    partColumns,
    idCol,
    titleCol: pick(sessionColumns, ["title", "name"]),
    projectCol: pick(sessionColumns, ["project", "project_path", "cwd", "directory", "path"]),
    updatedCol: pick(sessionColumns, ["updated_at", "time_updated", "timeUpdated", "created_at"]),
    parentCol: pick(sessionColumns, ["parent_id", "parentID", "parent_session_id", "parent"]),
    messageVersionExpr: `(SELECT COALESCE(MAX(m.rowid), 0) FROM message m WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`,
    partVersionExpr: partSessionCol
      ? `(SELECT COALESCE(MAX(p.rowid), 0) FROM part p WHERE p.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : messageIdCol && partMessageCol
        ? `(SELECT COALESCE(MAX(p.rowid), 0) FROM part p JOIN message m ON p.${quoteIdent(partMessageCol)} = m.${quoteIdent(messageIdCol)} WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`
        : "0",
  };
}

export function sessionSelectSql(context) {
  const { idCol, titleCol, projectCol, updatedCol, parentCol, messageVersionExpr, partVersionExpr } = context;
  const parentExpr = parentCol ? `s.${quoteIdent(parentCol)}` : "NULL";
  return `SELECT s.${quoteIdent(idCol)} AS id, ${titleCol ? `s.${quoteIdent(titleCol)}` : "NULL"} AS title, ${projectCol ? `s.${quoteIdent(projectCol)}` : "NULL"} AS project_path, ${updatedCol ? `s.${quoteIdent(updatedCol)}` : "NULL"} AS updated_at, ${parentExpr} AS parent_id, ${messageVersionExpr} AS message_version, ${partVersionExpr} AS part_version FROM session s`;
}

export function allSessionRows(context, dbPath) {
  return sqliteJson(dbPath, `${sessionSelectSql(context)} ORDER BY s.rowid DESC`);
}

export function sessionRowsById(context, dbPath, sessionId) {
  const sql = `${sessionSelectSql(context)} WHERE s.${quoteIdent(context.idCol)} = ${sqlString(sessionId)} ORDER BY s.rowid DESC`;
  return sqliteJson(dbPath, sql);
}

export function topLevelSessionRows(context, dbPath) {
  const where = context.parentCol
    ? ` WHERE (s.${quoteIdent(context.parentCol)} IS NULL OR s.${quoteIdent(context.parentCol)} = '')`
    : "";
  return sqliteJson(dbPath, `${sessionSelectSql(context)}${where} ORDER BY s.rowid DESC`);
}

export function childRowsForParents(context, dbPath, parentIds) {
  if (!context.parentCol || parentIds.length === 0) return [];
  const ids = parentIds.map(sqlString).join(", ");
  const sql = `${sessionSelectSql(context)} WHERE s.${quoteIdent(context.parentCol)} IN (${ids}) ORDER BY s.rowid ASC`;
  try {
    return sqliteJson(dbPath, sql);
  } catch {
    return [];
  }
}

export function listSessions(sourceLocation, options = {}) {
  const dbPath = expandPath(sourceLocation);
  if (!dbPath || !existsSync(dbPath)) return [];
  const context = sessionQueryContext(dbPath);
  if (!context) return [];
  const excludeIds = options.excludeIds instanceof Set
    ? options.excludeIds
    : new Set(options.excludeIds ?? []);
  // 子代理会话也必须出现在描述符里：增量同步靠这份集合给缺失会话打 missing，
  // 顶层列表由后端 user_visible = 0 过滤，不能在这里隐藏。
  return allSessionRows(context, dbPath)
    .filter((row) => !isInternalExecutionPath(row.project_path))
    .filter((row) => !excludeIds.has(String(row.id)))
    .map((row) => ({
      external_id: String(row.id),
      updated_at: row.updated_at == null ? null : String(row.updated_at),
      source_locator: dbPath,
      version_token: sessionVersionToken(row),
    }));
}
