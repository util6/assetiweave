import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { existsSync } from "node:fs";
import { expandPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import { normalizeTimestamp, sessionVersionToken } from "../../lib/protocol.mjs";
import { listTables, pick, quoteIdent, sqliteJson, sqlString } from "../../lib/sqlite.mjs";

function parseTimestampScore(value) {
  if (value == null) return Number.NEGATIVE_INFINITY;
  if (typeof value === "number" && Number.isFinite(value)) return value;
  const text = String(value).trim();
  if (!text) return Number.NEGATIVE_INFINITY;
  if (/^\d{10,16}$/.test(text)) {
    const num = Number(text);
    return Number.isFinite(num) ? (num >= 1e11 ? num : num * 1000) : Number.NEGATIVE_INFINITY;
  }
  const parsed = Date.parse(text);
  return Number.isFinite(parsed) ? parsed : Number.NEGATIVE_INFINITY;
}

function buildV1Context(dbPath, tables) {
  if (!tables.has("session") || !tables.has("message") || !tables.has("part")) return null;
  const sessionColumns = sqliteJson(dbPath, "PRAGMA table_info(session)").map((row) => row.name);
  const messageColumns = sqliteJson(dbPath, "PRAGMA table_info(message)").map((row) => row.name);
  const partColumns = sqliteJson(dbPath, "PRAGMA table_info(part)").map((row) => row.name);
  const idCol = pick(sessionColumns, ["id", "session_id"]);
  const messageSessionCol = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!idCol || !messageColumns.length || !partColumns.length || !messageSessionCol) return null;
  const messageIdCol = pick(messageColumns, ["id", "message_id"]);
  const partSessionCol = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partMessageCol = pick(partColumns, ["message_id", "messageID", "message"]);
  const messageTimeCol = pick(messageColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const partTimeCol = pick(partColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const messageMaxExpr = messageTimeCol ? `MAX(m.${quoteIdent(messageTimeCol)})` : "MAX(m.rowid)";
  const partMaxExpr = partTimeCol ? `MAX(p.${quoteIdent(partTimeCol)})` : "MAX(p.rowid)";
  return {
    table: "session",
    schemaVersion: "v1",
    sessionColumns,
    messageColumns,
    partColumns,
    idCol,
    titleCol: pick(sessionColumns, ["title", "name"]),
    projectCol: pick(sessionColumns, ["project", "project_path", "cwd", "directory", "path"]),
    updatedCol: pick(sessionColumns, ["updated_at", "time_updated", "timeUpdated", "created_at"]),
    parentCol: pick(sessionColumns, ["parent_id", "parentID", "parent_session_id", "parent"]),
    messageVersionExpr: `(SELECT COALESCE(${messageMaxExpr}, 0) || ':' || COUNT(*) FROM message m WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`,
    partVersionExpr: partSessionCol
      ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM part p WHERE p.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : messageIdCol && partMessageCol
        ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM part p JOIN message m ON p.${quoteIdent(partMessageCol)} = m.${quoteIdent(messageIdCol)} WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`
        : "0",
    msgCountExpr: "0",
    partCountExpr: "0",
  };
}

function buildV2Context(dbPath, tables) {
  if (!tables.has("session_v2") || !tables.has("session_message")) return null;
  const sessionColumns = sqliteJson(dbPath, "PRAGMA table_info(session_v2)").map((row) => row.name);
  const messageColumns = sqliteJson(dbPath, "PRAGMA table_info(session_message)").map((row) => row.name);
  const hasPartTable = tables.has("session_part");
  const partColumns = hasPartTable
    ? sqliteJson(dbPath, "PRAGMA table_info(session_part)").map((row) => row.name)
    : [];
  const idCol = pick(sessionColumns, ["id", "session_id"]);
  const msgSessionCol = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!idCol || !messageColumns.length || !msgSessionCol) return null;
  const msgTimeCol = pick(messageColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const partSessionCol = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partTimeCol = pick(partColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const msgMaxExpr = msgTimeCol ? `MAX(sm.${quoteIdent(msgTimeCol)})` : "MAX(sm.rowid)";
  const partMaxExpr = partTimeCol ? `MAX(sp.${quoteIdent(partTimeCol)})` : "MAX(sp.rowid)";
  return {
    table: "session_v2",
    schemaVersion: "v2",
    sessionColumns,
    messageColumns,
    partColumns,
    idCol,
    titleCol: pick(sessionColumns, ["title", "name"]),
    projectCol: pick(sessionColumns, ["directory", "project", "project_path", "cwd", "path"]),
    updatedCol: pick(sessionColumns, ["time_updated", "updated_at", "time_created", "created_at"]),
    parentCol: pick(sessionColumns, ["parent_id", "parentID", "parent_session_id", "parent"]),
    messageVersionExpr: `(SELECT COALESCE(${msgMaxExpr}, 0) || ':' || COUNT(*) FROM session_message sm WHERE sm.${quoteIdent(msgSessionCol)} = s.${quoteIdent(idCol)})`,
    partVersionExpr: hasPartTable && partSessionCol
      ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM session_part sp WHERE sp.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : "0",
    msgCountExpr: `(SELECT COUNT(*) FROM session_message sm WHERE sm.${quoteIdent(msgSessionCol)} = s.${quoteIdent(idCol)})`,
    partCountExpr: hasPartTable && partSessionCol
      ? `(SELECT COUNT(*) FROM session_part sp WHERE sp.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : "0",
  };
}

export function sessionQueryContext(dbPath) {
  const tables = listTables(dbPath);
  const v1 = buildV1Context(dbPath, tables);
  const v2 = buildV2Context(dbPath, tables);
  if (!v1 && !v2) return null;
  return {
    v1,
    v2,
    idCol: v2?.idCol ?? v1.idCol,
    parentCol: v2?.parentCol ?? v1?.parentCol ?? null,
    messageColumns: v1?.messageColumns ?? [],
    partColumns: v1?.partColumns ?? [],
  };
}

export function sessionSelectSql(subCtx) {
  const {
    table,
    schemaVersion,
    idCol,
    titleCol,
    projectCol,
    updatedCol,
    parentCol,
    messageVersionExpr,
    partVersionExpr,
    msgCountExpr,
    partCountExpr,
  } = subCtx;
  const parentExpr = parentCol ? `s.${quoteIdent(parentCol)}` : "NULL";
  return `SELECT s.${quoteIdent(idCol)} AS id, ${titleCol ? `s.${quoteIdent(titleCol)}` : "NULL"} AS title, ${projectCol ? `s.${quoteIdent(projectCol)}` : "NULL"} AS project_path, ${updatedCol ? `s.${quoteIdent(updatedCol)}` : "NULL"} AS updated_at, ${parentExpr} AS parent_id, ${messageVersionExpr} AS message_version, ${partVersionExpr} AS part_version, ${sqlString(schemaVersion)} AS schema_version, ${msgCountExpr} AS v2_msg_count, ${partCountExpr} AS v2_part_count FROM ${quoteIdent(table)} s`;
}

function hasNoVersionRows(versionValue) {
  const text = String(versionValue ?? "0").trim();
  if (!text || text === "0") return true;
  const colon = text.lastIndexOf(":");
  if (colon >= 0) return Number(text.slice(colon + 1)) === 0;
  return Number(text) === 0;
}

function shouldPreferV2OverV1(v1Row, v2Row) {
  const v2Time = parseTimestampScore(v2Row.updated_at);
  const v1Time = parseTimestampScore(v1Row.updated_at);
  if (Number.isFinite(v2Time) && Number.isFinite(v1Time) && v2Time > v1Time) {
    return true;
  }
  if (Number(v2Row.v2_part_count ?? 0) > 0) {
    return true;
  }
  if (hasNoVersionRows(v1Row.message_version) && Number(v2Row.v2_msg_count ?? 0) > 0) {
    return true;
  }
  return false;
}

export function mergeSessionRows(v1Rows, v2Rows, sortDirection = "DESC") {
  if (v2Rows.length === 0) return v1Rows;
  if (v1Rows.length === 0) return v2Rows;
  const merged = new Map();
  for (const row of v1Rows) {
    merged.set(String(row.id), row);
  }
  for (const row of v2Rows) {
    const key = String(row.id);
    const existing = merged.get(key);
    if (!existing || shouldPreferV2OverV1(existing, row)) {
      merged.set(key, row);
    }
  }
  const list = [...merged.values()];
  list.sort((a, b) => {
    const scoreA = parseTimestampScore(a.updated_at);
    const scoreB = parseTimestampScore(b.updated_at);
    if (scoreA !== scoreB) {
      return sortDirection === "ASC" ? scoreA - scoreB : scoreB - scoreA;
    }
    return String(a.id).localeCompare(String(b.id));
  });
  return list;
}

function querySubContext(subCtx, dbPath, whereClause, orderDir) {
  if (!subCtx) return [];
  return sqliteJson(dbPath, `${sessionSelectSql(subCtx)}${whereClause} ORDER BY s.rowid ${orderDir}`);
}

export function allSessionRows(context, dbPath) {
  if (context.table) {
    return querySubContext(context, dbPath, "", "DESC");
  }
  const v1Rows = querySubContext(context.v1, dbPath, "", "DESC");
  const v2Rows = querySubContext(context.v2, dbPath, "", "DESC");
  return mergeSessionRows(v1Rows, v2Rows, "DESC");
}

export function sessionRowsById(context, dbPath, sessionId) {
  if (context.table) {
    const where = ` WHERE s.${quoteIdent(context.idCol)} = ${sqlString(sessionId)}`;
    return querySubContext(context, dbPath, where, "DESC");
  }
  const v1Rows = context.v1
    ? querySubContext(context.v1, dbPath, ` WHERE s.${quoteIdent(context.v1.idCol)} = ${sqlString(sessionId)}`, "DESC")
    : [];
  const v2Rows = context.v2
    ? querySubContext(context.v2, dbPath, ` WHERE s.${quoteIdent(context.v2.idCol)} = ${sqlString(sessionId)}`, "DESC")
    : [];
  return mergeSessionRows(v1Rows, v2Rows, "DESC");
}

export function topLevelSessionRows(context, dbPath) {
  const topWhere = (subCtx) => subCtx?.parentCol
    ? ` WHERE (s.${quoteIdent(subCtx.parentCol)} IS NULL OR s.${quoteIdent(subCtx.parentCol)} = '')`
    : "";
  if (context.table) {
    return querySubContext(context, dbPath, topWhere(context), "DESC");
  }
  const v1Rows = querySubContext(context.v1, dbPath, topWhere(context.v1), "DESC");
  const v2Rows = querySubContext(context.v2, dbPath, topWhere(context.v2), "DESC");
  return mergeSessionRows(v1Rows, v2Rows, "DESC");
}

export function childRowsForParents(context, dbPath, parentIds) {
  if (parentIds.length === 0) return [];
  const ids = parentIds.map(sqlString).join(", ");
  const queryChildren = (subCtx) => {
    if (!subCtx?.parentCol) return [];
    const where = ` WHERE s.${quoteIdent(subCtx.parentCol)} IN (${ids})`;
    try {
      return querySubContext(subCtx, dbPath, where, "ASC");
    } catch {
      return [];
    }
  };
  if (context.table) {
    return queryChildren(context);
  }
  const v1Rows = queryChildren(context.v1);
  const v2Rows = queryChildren(context.v2);
  return mergeSessionRows(v1Rows, v2Rows, "ASC");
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
      updated_at: normalizeTimestamp(row.updated_at),
      source_locator: dbPath,
      version_token: appendPolicyFingerprint(sessionVersionToken(row)),
    }));
}
