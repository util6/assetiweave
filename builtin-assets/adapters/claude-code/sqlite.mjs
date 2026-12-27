import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

export const HAS_NATIVE_SQLITE = Boolean(DatabaseSync);
export const SQLITE_MAX_BUFFER_BYTES = 64 * 1024 * 1024;

export function sleepSync(ms) {
  const duration = Math.max(0, Number(ms) || 0);
  if (duration === 0) return;
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, duration);
  } catch {
    const end = Date.now() + duration;
    while (Date.now() < end) {}
  }
}

export function isBusyError(error) {
  const message = String(error?.message ?? error ?? "").toLowerCase();
  const code = String(error?.code ?? "").toUpperCase();
  return message.includes("busy")
    || message.includes("locked")
    || code === "SQLITE_BUSY"
    || code === "SQLITE_LOCKED";
}

export function quoteIdent(name) {
  return `"${String(name).replaceAll("\"", "\"\"")}"`;
}

export function quoteSqlString(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

export const sqlString = quoteSqlString;

export function escapeSqlValue(value) {
  if (value === null || value === undefined) return "NULL";
  if (typeof value === "boolean") return value ? "1" : "0";
  if (typeof value === "number") return Number.isFinite(value) ? String(value) : "NULL";
  if (typeof value === "bigint") return String(value);
  return quoteSqlString(value);
}

/**
 * Bind `?` placeholders for the `sqlite3` CLI fallback while preserving `?`
 * characters inside single-quoted string literals, double-quoted identifiers,
 * `--` line comments, and block comments.
 * @param {string} sql
 * @param {Array<unknown>} [params=[]]
 * @returns {string}
 */
export function bindSqlForCli(sql, params = []) {
  const source = String(sql ?? "");
  if (!Array.isArray(params) || params.length === 0) return source;
  let out = "";
  let index = 0;
  let paramIndex = 0;
  let state = "normal";

  while (index < source.length) {
    const ch = source[index];
    const next = source[index + 1];

    if (state === "single") {
      out += ch;
      if (ch === "'") {
        if (next === "'") {
          out += next;
          index += 2;
          continue;
        }
        state = "normal";
      }
      index += 1;
      continue;
    }

    if (state === "double") {
      out += ch;
      if (ch === "\"") {
        if (next === "\"") {
          out += next;
          index += 2;
          continue;
        }
        state = "normal";
      }
      index += 1;
      continue;
    }

    if (state === "line_comment") {
      out += ch;
      if (ch === "\n") state = "normal";
      index += 1;
      continue;
    }

    if (state === "block_comment") {
      out += ch;
      if (ch === "*" && next === "/") {
        out += next;
        index += 2;
        state = "normal";
        continue;
      }
      index += 1;
      continue;
    }

    if (ch === "'") {
      out += ch;
      state = "single";
      index += 1;
      continue;
    }
    if (ch === "\"") {
      out += ch;
      state = "double";
      index += 1;
      continue;
    }
    if (ch === "-" && next === "-") {
      out += "--";
      state = "line_comment";
      index += 2;
      continue;
    }
    if (ch === "/" && next === "*") {
      out += "/*";
      state = "block_comment";
      index += 2;
      continue;
    }
    if (ch === "?") {
      out += escapeSqlValue(params[paramIndex]);
      paramIndex += 1;
      index += 1;
      continue;
    }

    out += ch;
    index += 1;
  }

  return out;
}

export function queryAll(dbPath, sql, params = [], options = {}) {
  const {
    retries = 4,
    busyTimeoutMs = 5000,
    retryDelayMs = 80,
    timeout = 15000,
    maxBuffer = SQLITE_MAX_BUFFER_BYTES,
    throwOnError = false,
  } = options;

  if (!dbPath || !existsSync(dbPath)) {
    if (throwOnError) {
      throw new Error(`SQLite database not found: ${dbPath}`);
    }
    return [];
  }

  const resolved = path.resolve(dbPath);
  const safeBusyTimeout = Math.max(0, Math.trunc(Number(busyTimeoutMs) || 0));
  const maxAttempts = Math.max(1, Math.trunc(Number(retries) || 1));
  let lastError = null;

  for (let attempt = 0; attempt < maxAttempts; attempt += 1) {
    if (DatabaseSync) {
      let db = null;
      try {
        db = new DatabaseSync(resolved, { readOnly: true });
        try {
          db.exec(`PRAGMA busy_timeout = ${safeBusyTimeout};`);
        } catch {}
        return db.prepare(sql).all(...params);
      } catch (error) {
        lastError = error instanceof Error ? error : new Error(String(error));
        if (attempt + 1 < maxAttempts && isBusyError(lastError)) {
          sleepSync(retryDelayMs * (attempt + 1));
          continue;
        }
        if (throwOnError) throw lastError;
        return [];
      } finally {
        if (db) {
          try { db.close(); } catch {}
        }
      }
    }

    const renderedSql = bindSqlForCli(sql, params);
    const result = spawnSync(
      "sqlite3",
      ["-readonly", "-json", "-cmd", `.timeout ${safeBusyTimeout}`, resolved, renderedSql],
      {
        encoding: "utf8",
        timeout,
        maxBuffer,
      },
    );

    if (!result.error && result.status === 0) {
      try {
        const text = String(result.stdout ?? "").trim();
        return text ? JSON.parse(text) : [];
      } catch (parseError) {
        lastError = parseError instanceof Error ? parseError : new Error(String(parseError));
        if (throwOnError) throw lastError;
        return [];
      }
    }

    const errMsg = (
      result.error
        ? result.error.message
        : result.stderr || `sqlite3 exited with ${result.status}`
    ).trim();
    lastError = new Error(errMsg);

    if (attempt + 1 < maxAttempts && isBusyError(lastError)) {
      sleepSync(retryDelayMs * (attempt + 1));
      continue;
    }
    if (throwOnError) throw lastError;
    return [];
  }

  if (throwOnError && lastError) throw lastError;
  return [];
}

export function sqliteJson(dbPath, sql, maxRetries = 3, options = {}) {
  return queryAll(dbPath, sql, [], {
    retries: maxRetries,
    busyTimeoutMs: 10000,
    retryDelayMs: 200,
    timeout: 30000,
    throwOnError: true,
    ...options,
  });
}

export function queryOne(dbPath, sql, params = [], options = {}) {
  return queryAll(dbPath, sql, params, options)[0] ?? null;
}

export function listTables(dbPath, options = {}) {
  const rows = queryAll(dbPath, "SELECT name FROM sqlite_master WHERE type = 'table';", [], options);
  return new Set(rows.map((row) => row?.name).filter((name) => typeof name === "string"));
}

export function tableColumns(dbPath, tableName, options = {}) {
  const rawName = String(tableName ?? "");
  if (!rawName || !/^[A-Za-z0-9_]+$/.test(rawName)) return new Set();
  const rows = queryAll(dbPath, `PRAGMA table_info(${quoteIdent(rawName)});`, [], options);
  return new Set(rows.map((row) => row?.name).filter((name) => typeof name === "string"));
}

export function tableExists(dbPath, tableName, options = {}) {
  return queryAll(
    dbPath,
    "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?;",
    [String(tableName ?? "")],
    options,
  ).length > 0;
}
