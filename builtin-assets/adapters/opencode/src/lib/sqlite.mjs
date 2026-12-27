import { existsSync } from "node:fs";
import {
  SQLITE_MAX_BUFFER_BYTES,
  listTables as rawListTables,
  quoteIdent,
  sleepSync,
  sqlString,
  sqliteJson as rawSqliteJson,
  tableColumns as rawTableColumns,
} from "../../sqlite.mjs";
import { expandPath } from "./paths.mjs";

export { SQLITE_MAX_BUFFER_BYTES, quoteIdent, sleepSync, sqlString };

export function sqliteJson(dbPath, sql, maxRetries = 3) {
  return rawSqliteJson(expandPath(dbPath), sql, maxRetries);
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
  const resolved = expandPath(dbPath);
  if (!resolved || !existsSync(resolved)) return new Set();
  return rawListTables(resolved, { throwOnError: true });
}

export function tableColumns(dbPath, table) {
  const resolved = expandPath(dbPath);
  if (!resolved || !existsSync(resolved)) return new Set();
  return rawTableColumns(resolved, table, { throwOnError: true });
}
