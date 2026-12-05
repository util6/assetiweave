import { spawnSync } from "node:child_process";
import path from "node:path";
import { expandPath } from "./paths.mjs";

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

export const SQLITE_MAX_BUFFER_BYTES = 64 * 1024 * 1024;

export function quoteIdent(name) {
  return `"${String(name).replaceAll("\"", "\"\"")}"`;
}

export function sqlString(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

export function sleepSync(ms) {
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
  } catch {
    const end = Date.now() + ms;
    while (Date.now() < end) {}
  }
}

export function sqliteJson(dbPath, sql, maxRetries = 3) {
  const resolved = path.resolve(expandPath(dbPath));
  let lastError = null;

  if (DatabaseSync) {
    for (let attempt = 0; attempt < maxRetries; attempt++) {
      let db = null;
      try {
        db = new DatabaseSync(resolved, { readOnly: true });
        try {
          db.exec("PRAGMA busy_timeout = 10000;");
        } catch {}
        return db.prepare(sql).all();
      } catch (err) {
        const errMsg = err instanceof Error ? err.message : String(err);
        lastError = new Error(errMsg);
        if (errMsg.includes("database is locked") || errMsg.includes("busy")) {
          sleepSync(200 * (attempt + 1));
          continue;
        }
        throw lastError;
      } finally {
        if (db) {
          try { db.close(); } catch {}
        }
      }
    }
    throw lastError;
  }

  const uri = `file:${resolved}?mode=ro`;

  for (let attempt = 0; attempt < maxRetries; attempt++) {
    let result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", uri, sql], {
      encoding: "utf8",
      maxBuffer: SQLITE_MAX_BUFFER_BYTES,
    });

    if (result.status !== 0 && result.stderr && (result.stderr.includes("unable to open database") || result.stderr.includes("URI"))) {
      result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", resolved, sql], {
        encoding: "utf8",
        maxBuffer: SQLITE_MAX_BUFFER_BYTES,
      });
    }

    if (!result.error && result.status === 0) {
      const text = result.stdout.trim();
      return text ? JSON.parse(text) : [];
    }

    const errMsg = (result.error ? result.error.message : result.stderr || `sqlite3 exited with ${result.status}`).trim();
    lastError = new Error(errMsg);

    if (errMsg.includes("database is locked") || errMsg.includes("busy")) {
      sleepSync(200 * (attempt + 1));
      continue;
    }
    break;
  }

  throw lastError;
}

const tableColumnsCache = new Map();

export function tableColumns(dbPath, table) {
  const key = `${dbPath}\0${table}`;
  const cached = tableColumnsCache.get(key);
  if (cached) return cached;
  const rows = sqliteJson(dbPath, `PRAGMA table_info(${quoteIdent(table)})`);
  const cols = new Set(rows.map((row) => String(row.name)));
  tableColumnsCache.set(key, cols);
  return cols;
}
