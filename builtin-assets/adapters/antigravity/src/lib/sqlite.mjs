import { existsSync, statSync } from "node:fs";
import {
  HAS_NATIVE_SQLITE,
  listTables,
  queryAll,
  queryOne,
  sleepSync,
  tableColumns,
} from "../../sqlite.mjs";

export { HAS_NATIVE_SQLITE, listTables, queryAll, queryOne, sleepSync, tableColumns };

export function hasValidConversationSteps(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return false;
  try {
    const stat = statSync(dbPath);
    if (!stat.isFile() || stat.size === 0) return false;
  } catch {
    return false;
  }
  const row = queryOne(dbPath, "SELECT count(*) AS count FROM steps;", [], {
    timeout: 3000,
    busyTimeoutMs: 5000,
  });
  return Number(row?.count ?? 0) > 0;
}
