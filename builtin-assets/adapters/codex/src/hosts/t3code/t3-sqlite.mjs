import { existsSync } from "node:fs";
import { sqliteJson } from "../../lib/sqlite.mjs";

function escapeValue(value) {
  if (value === null || value === undefined) return "NULL";
  if (typeof value === "number") return Number.isFinite(value) ? String(value) : "NULL";
  if (typeof value === "bigint") return String(value);
  return `'${String(value).replace(/'/g, "''")}'`;
}

/**
 * 将 `?` 占位符按顺序渲染为 SQLite 字面量。
 * 查询值全部来自本包内部（数据库标识、线程 ID），不接收外部拼接 SQL。
 */
function bindParams(sql, params) {
  if (!params.length) return sql;
  let index = 0;
  return sql.replace(/\?/g, () => escapeValue(params[index++]));
}

/**
 * 只读查询 T3 编排库；数据库缺失、结构不匹配或瞬时锁竞争时静默降级为空数组，
 * 绝不阻断原生扫描。
 */
export function queryAll(dbPath, sql, params = []) {
  if (!dbPath || !existsSync(dbPath)) return [];
  try {
    return sqliteJson(dbPath, bindParams(sql, params));
  } catch {
    return [];
  }
}

export function listTables(dbPath) {
  return new Set(
    queryAll(dbPath, "SELECT name FROM sqlite_master WHERE type='table';")
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
}

export function tableColumns(dbPath, tableName) {
  if (!/^[A-Za-z0-9_]+$/.test(String(tableName ?? ""))) return new Set();
  return new Set(
    queryAll(dbPath, `PRAGMA table_info(${tableName});`)
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
}

/** 只提取短标量字段；JSON 路径始终是本模块内部常量。 */
export function jsonAt(qualifiedColumn, jsonPath) {
  return `(CASE WHEN json_valid(${qualifiedColumn}) THEN json_extract(${qualifiedColumn}, '${jsonPath}') END)`;
}

export function columnOrNull(columns, name, alias = name, qualifier = "t") {
  return columns.has(name) ? `${qualifier}.${name} AS ${alias}` : `NULL AS ${alias}`;
}
