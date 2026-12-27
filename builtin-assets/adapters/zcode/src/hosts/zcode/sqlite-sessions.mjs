import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, INTERNAL_EXECUTION_SEGMENTS, isInternalExecutionPath } from "../../lib/paths.mjs";
import { sqliteJson, sqlString, tableColumns } from "../../lib/sqlite.mjs";

export function sourceDatabase(location) {
  const expanded = expandPath(location);
  if (!expanded) return expanded;
  const resolved = path.resolve(expanded);
  if (existsSync(resolved) && statSync(resolved).isDirectory()) {
    for (const candidate of [
      path.join(resolved, "db", "db.sqlite"),
      path.join(resolved, "cli", "db", "db.sqlite"),
      path.join(resolved, "db.sqlite"),
      path.join(resolved, "zcode.db"),
    ]) {
      if (existsSync(candidate) && statSync(candidate).isFile()) {
        return candidate;
      }
    }
  }
  return resolved;
}

export function validateSchema(dbPath) {
  if (!existsSync(dbPath) || !statSync(dbPath).isFile()) {
    throw new Error(`ZCode SQLite database not found: ${dbPath}`);
  }
  const required = {
    session: ["id", "title", "time_updated"],
    message: ["id", "session_id", "time_created", "data"],
    part: ["id", "message_id", "session_id", "time_created", "data"],
  };
  for (const [table, columns] of Object.entries(required)) {
    const existing = tableColumns(dbPath, table);
    const missing = columns.filter((col) => !existing.has(col));
    if (missing.length > 0) {
      throw new Error(`ZCode table ${table} is missing required columns: ${missing.sort().join(", ")}`);
    }
  }
}

export function configuredLimit(config) {
  if (!config || typeof config !== "object" || config.max_sessions == null) return null;
  const value = config.max_sessions;
  if (!Number.isInteger(value) || typeof value === "boolean") {
    throw new Error("source.config.max_sessions must be an integer");
  }
  return Math.max(value, 1);
}

export function sessionRows(dbPath, sessionId, maxSessions = null) {
  const columns = tableColumns(dbPath, "session");
  const messageCols = tableColumns(dbPath, "message");
  const partCols = tableColumns(dbPath, "part");
  const msgTimeMax = messageCols.has("time_updated") ? "MAX(time_updated)" : "MAX(time_created)";
  const partTimeMax = partCols.has("time_updated") ? "MAX(time_updated)" : "MAX(time_created)";
  const projectExpression = columns.has("path") && columns.has("directory")
    ? "COALESCE(NULLIF(path, ''), NULLIF(directory, ''))"
    : columns.has("path")
      ? "path"
      : columns.has("directory")
        ? "directory"
        : "NULL";
  const filters = [];
  if (sessionId) {
    filters.push(`id = ${sqlString(sessionId)}`);
  }
  if (projectExpression !== "NULL") {
    const normalizedExpr = `LOWER(REPLACE(COALESCE(${projectExpression}, ''), '\\', '/')) || '/'`;
    const segmentClauses = INTERNAL_EXECUTION_SEGMENTS.map(
      (seg) => `${normalizedExpr} LIKE '%/${seg}/%'`,
    );
    filters.push(`NOT (${segmentClauses.join(" OR ")})`);
  }
  let query = `
    SELECT id, title, ${projectExpression} AS project_path, time_updated,
           COALESCE((SELECT COALESCE(${msgTimeMax}, 0) || ':' || COUNT(*) || ':' || COALESCE(MAX(rowid), 0) || ':' || COALESCE(SUM(LENGTH(COALESCE(data, ''))), 0)
                     FROM message WHERE session_id = session.id), '') AS message_marker,
           COALESCE((SELECT COALESCE(${partTimeMax}, 0) || ':' || COUNT(*) || ':' || COALESCE(MAX(rowid), 0) || ':' || COALESCE(SUM(LENGTH(COALESCE(data, ''))), 0)
                     FROM part WHERE session_id = session.id), '') AS part_marker
    FROM session
  `;
  if (filters.length > 0) {
    query += ` WHERE ${filters.join(" AND ")}`;
  }
  query += " ORDER BY time_updated DESC, id DESC";
  if (Number.isInteger(maxSessions) && maxSessions > 0) {
    query += ` LIMIT ${maxSessions}`;
  }
  return sqliteJson(dbPath, query).filter((row) => !isInternalExecutionPath(row.project_path));
}
