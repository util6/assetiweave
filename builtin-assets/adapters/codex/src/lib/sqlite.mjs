import { spawnSync } from "node:child_process";
import path from "node:path";
import { expandPath } from "./paths.mjs";

/** sqlite3 子进程标准输出上限 (64MB)，用于兼容标题或全量读取中的较大结果集 */
export const SQLITE_OUTPUT_BUFFER_BYTES = 64 * 1024 * 1024;

export function sleepSync(ms) {
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
  } catch {
    const end = Date.now() + ms;
    while (Date.now() < end) {}
  }
}

/**
 * 通过子进程调用 `sqlite3 -json` 命令行工具查询 SQLite 数据库并返回解析后的 JSON 数组
 * @param {string} dbPath - SQLite 数据库文件路径
 * @param {string} sql - 欲执行的 SQL 查询语句
 * @param {number} maxRetries - 最大重试次数
 * @returns {Array<object>} 查询结果对象数组
 */
export function sqliteJson(dbPath, sql, maxRetries = 3) {
  const resolved = path.resolve(expandPath(dbPath));
  const uri = `file:${resolved}?mode=ro`;
  let lastError = null;

  for (let attempt = 0; attempt < maxRetries; attempt++) {
    let result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", uri, sql], {
      encoding: "utf8",
      maxBuffer: SQLITE_OUTPUT_BUFFER_BYTES,
    });

    if (result.status !== 0 && result.stderr && (result.stderr.includes("unable to open database") || result.stderr.includes("URI"))) {
      result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", resolved, sql], {
        encoding: "utf8",
        maxBuffer: SQLITE_OUTPUT_BUFFER_BYTES,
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

/**
 * 对 SQL 标识符 (如表名、列名) 进行安全转义转置，防止 SQL 注入风险
 * @param {string} name - 列名或表名
 * @returns {string} 双引号包裹并转义好的标识符字符串
 */
export function quoteIdent(name) {
  return `"${String(name).replaceAll("\"", "\"\"")}"`;
}

/**
 * 将 SQL 字符串值转义为 SQLite 字面量。
 * @param {unknown} value - SQL 查询参数值
 * @returns {string} 单引号包裹并转义后的字面量
 */
export function quoteSqlString(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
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
    return sqliteJson(
      dbPath,
      `SELECT name FROM sqlite_master WHERE type = 'table' AND name = ${quoteSqlString(table)}`,
    ).length > 0;
  } catch {
    return false;
  }
}
