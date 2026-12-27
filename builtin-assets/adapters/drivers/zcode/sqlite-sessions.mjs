function joinPath(base, rel) {
  const left = String(base || "").replace(/[\\/]+$/, "");
  const right = String(rel || "").replace(/^[\\/]+/, "");
  if (!left) return right;
  if (!right) return left;
  return `${left}/${right}`;
}

export function sourceDatabase(host, location) {
  const expanded = host.path.expandHome(location);
  if (!expanded) return expanded;
  const info = host.fs.stat(expanded);
  if (info && info.isDir) {
    for (const rel of [
      "db/db.sqlite",
      "cli/db/db.sqlite",
      "db.sqlite",
      "zcode.db",
    ]) {
      const candidate = joinPath(expanded, rel);
      const candidateInfo = host.fs.stat(candidate);
      if (candidateInfo && candidateInfo.isFile) {
        return candidate;
      }
    }
  }
  return expanded;
}

function tableColumns(host, dbPath, table) {
  const safeTable = String(table).replace(/[^a-zA-Z0-9_]/g, "");
  const rows = host.sqlite.query(dbPath, `PRAGMA table_info(${safeTable})`, []);
  return new Set(rows.map((row) => String(row.name)));
}

export function validateSchema(host, dbPath) {
  const info = host.fs.stat(dbPath);
  if (!info || !info.isFile) {
    throw new Error(`ZCode SQLite database not found: ${dbPath}`);
  }
  const required = {
    session: ["id", "title", "time_updated"],
    message: ["id", "session_id", "time_created", "data"],
    part: ["id", "message_id", "session_id", "time_created", "data"],
  };
  for (const [table, columns] of Object.entries(required)) {
    const existing = tableColumns(host, dbPath, table);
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

export function sessionVersionToken(host, row) {
  const payload = [
    String(row.id ?? ""),
    String(row.title ?? ""),
    String(row.project_path ?? ""),
    String(row.time_updated ?? ""),
    String(row.message_marker ?? ""),
    String(row.part_marker ?? ""),
  ].join("\n");
  return `zcode-v1:${host.sha256(payload)}`;
}

export function sessionRows(host, dbPath, sessionId, maxSessions = null) {
  const columns = tableColumns(host, dbPath, "session");
  const messageCols = tableColumns(host, dbPath, "message");
  const partCols = tableColumns(host, dbPath, "part");
  const msgTimeMax = messageCols.has("time_updated") ? "MAX(time_updated)" : "MAX(time_created)";
  const partTimeMax = partCols.has("time_updated") ? "MAX(time_updated)" : "MAX(time_created)";
  const projectExpression = columns.has("path") && columns.has("directory")
    ? "COALESCE(NULLIF(path, ''), NULLIF(directory, ''))"
    : columns.has("path")
      ? "path"
      : columns.has("directory")
        ? "directory"
        : "NULL";

  const conditions = [];
  const params = [];
  if (sessionId) {
    conditions.push("id = ?");
    params.push(sessionId);
  }

  let sql = `
    SELECT id, title, ${projectExpression} AS project_path, time_updated,
           COALESCE((SELECT COALESCE(${msgTimeMax}, 0) || ':' || COUNT(*) || ':' || COALESCE(MAX(rowid), 0) || ':' || COALESCE(SUM(LENGTH(COALESCE(data, ''))), 0)
                     FROM message WHERE session_id = session.id), '') AS message_marker,
           COALESCE((SELECT COALESCE(${partTimeMax}, 0) || ':' || COUNT(*) || ':' || COALESCE(MAX(rowid), 0) || ':' || COALESCE(SUM(LENGTH(COALESCE(data, ''))), 0)
                     FROM part WHERE session_id = session.id), '') AS part_marker
    FROM session
  `;
  if (conditions.length > 0) {
    sql += ` WHERE ${conditions.join(" AND ")}`;
  }
  sql += " ORDER BY time_updated DESC, id DESC";
  if (Number.isInteger(maxSessions) && maxSessions > 0) {
    sql += ` LIMIT ${maxSessions}`;
  }

  return host.sqlite
    .query(dbPath, sql, params)
    .filter((row) => !host.path.isInternalExecutionPath(row.project_path));
}
