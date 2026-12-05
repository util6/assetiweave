import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { expandPath } from "./paths.mjs";

export const SQLITE_MAX_BUFFER_BYTES = 64 * 1024 * 1024;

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
  const uri = `file:${resolved}?mode=ro`;
  let lastError = null;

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

export function quoteIdent(name) {
  return `"${String(name).replaceAll("\"", "\"\"")}"`;
}

export function sqlString(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

export function jsonExtract(column, jsonPath) {
  const ident = quoteIdent(column);
  return `CASE WHEN ${ident} IS NOT NULL AND json_valid(${ident}) THEN json_extract(${ident}, ${sqlString(jsonPath)}) ELSE NULL END`;
}

export function sqlCoalesce(expressions) {
  return `COALESCE(${expressions.join(", ")})`;
}

export function pick(columns, candidates) {
  return candidates.find((name) => columns.includes(name));
}

export function listTables(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return new Set();
  return new Set(
    sqliteJson(dbPath, "SELECT name FROM sqlite_master WHERE type = 'table'")
      .map((row) => String(row.name)),
  );
}

export function tableColumns(dbPath, table) {
  if (!dbPath || !existsSync(dbPath)) return new Set();
  return new Set(
    sqliteJson(dbPath, `PRAGMA table_info(${quoteIdent(table)})`)
      .map((row) => String(row.name)),
  );
}
