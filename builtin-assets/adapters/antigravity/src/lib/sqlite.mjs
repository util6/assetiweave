import { execFileSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

function isBusyError(error) {
  const msg = String(error?.message ?? error ?? "").toLowerCase();
  return msg.includes("busy") || msg.includes("locked") || error?.code === "ERR_SQLITE_ERROR" && msg.includes("lock");
}

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function escapeSqlValue(value) {
  if (value === null || value === undefined) return "NULL";
  if (typeof value === "number") return Number.isFinite(value) ? String(value) : "NULL";
  if (typeof value === "bigint") return String(value);
  return `'${String(value).replace(/'/g, "''")}'`;
}

function bindSqlForCli(sql, params = []) {
  if (!params.length) return sql;
  let index = 0;
  return sql.replace(/\?/g, () => escapeSqlValue(params[index++]));
}

export function queryAll(dbPath, sql, params = [], options = {}) {
  if (!dbPath || !existsSync(dbPath)) return [];
  const maxAttempts = options.retries ?? 3;
  const maxBuffer = options.maxBuffer ?? 50 * 1024 * 1024;
  const timeout = options.timeout ?? 2500;

  for (let attempt = 0; attempt < maxAttempts; attempt += 1) {
    if (DatabaseSync) {
      let db = null;
      try {
        db = new DatabaseSync(dbPath, { readOnly: true });
        try {
          db.exec("PRAGMA busy_timeout = 1000;");
        } catch {}
        const stmt = db.prepare(sql);
        return stmt.all(...params);
      } catch (error) {
        if (attempt + 1 < maxAttempts && isBusyError(error)) {
          sleepSync(40 * (attempt + 1));
          continue;
        }
        return options.throwOnError ? (() => { throw error; })() : [];
      } finally {
        if (db) {
          try { db.close(); } catch {}
        }
      }
    } else {
      try {
        const renderedSql = bindSqlForCli(sql, params);
        const raw = execFileSync("sqlite3", ["-readonly", "-json", dbPath, renderedSql], {
          encoding: "utf8",
          timeout,
          maxBuffer,
        });
        return JSON.parse(raw || "[]");
      } catch (error) {
        if (attempt + 1 < maxAttempts && isBusyError(error)) {
          sleepSync(40 * (attempt + 1));
          continue;
        }
        return options.throwOnError ? (() => { throw error; })() : [];
      }
    }
  }
  return [];
}

export function queryOne(dbPath, sql, params = [], options = {}) {
  const rows = queryAll(dbPath, sql, params, options);
  return rows[0] ?? null;
}

export function listTables(dbPath) {
  const rows = queryAll(dbPath, "SELECT name FROM sqlite_master WHERE type='table';");
  return new Set(rows.map((row) => row?.name).filter((name) => typeof name === "string"));
}

export function tableColumns(dbPath, tableName) {
  if (!/^[A-Za-z0-9_]+$/.test(String(tableName ?? ""))) return new Set();
  const rows = queryAll(dbPath, `PRAGMA table_info(${tableName});`);
  return new Set(rows.map((row) => row?.name).filter((name) => typeof name === "string"));
}

export function hasValidConversationSteps(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return false;
  try {
    const stat = statSync(dbPath);
    if (!stat.isFile() || stat.size === 0) return false;
  } catch {
    return false;
  }
  const row = queryOne(dbPath, "SELECT count(*) AS count FROM steps;", [], { timeout: 500 });
  return Number(row?.count ?? 0) > 0;
}
