import {
  SQLITE_MAX_BUFFER_BYTES,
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

export function tableColumns(dbPath, table) {
  return rawTableColumns(expandPath(dbPath), table, { throwOnError: true });
}
