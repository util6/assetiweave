import {
  SQLITE_MAX_BUFFER_BYTES,
  quoteIdent,
  quoteSqlString,
  sleepSync,
  sqliteJson as rawSqliteJson,
  tableExists as rawTableExists,
} from "../../sqlite.mjs";
import { expandPath } from "./paths.mjs";

/** sqlite3 / SQLite 读取缓冲区上限 (64MB)，用于兼容标题或全量读取中的较大结果集 */
export const SQLITE_OUTPUT_BUFFER_BYTES = SQLITE_MAX_BUFFER_BYTES;

export { quoteIdent, quoteSqlString, sleepSync };

export function sqliteJson(dbPath, sql, maxRetries = 3) {
  return rawSqliteJson(expandPath(dbPath), sql, maxRetries);
}

/**
 * 从给定的数据库列名列表中，匹配并返回第一个存在的候选列名
 * @param {Array<string>} columns - 数据库表中实际存在的列名列表
 * @param {Array<string>} candidates - 期望匹配的候选列名列表
 * @returns {string|undefined} 匹配到的列名
 */
export function pick(columns, candidates) {
  return candidates.find((name) => columns.includes(name));
}

export function tableExists(dbPath, table) {
  try {
    return rawTableExists(expandPath(dbPath), table, { throwOnError: true });
  } catch {
    return false;
  }
}
