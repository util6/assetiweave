import { existsSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";
import { listTables } from "./t3-sqlite.mjs";

const THREADS_TABLE = "orchestration_v2_projection_threads";

function isRegularFile(filePath) {
  try {
    return statSync(filePath).isFile();
  } catch {
    return false;
  }
}

/** 探测 T3 编排库方言：必须同时具备 threads 与 provider 线程/轮次表。 */
export function detectT3SchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath) || !isRegularFile(dbPath)) return false;
  const tables = listTables(dbPath);
  return tables.has(THREADS_TABLE)
    && (tables.has("orchestration_v2_projection_provider_turns")
      || tables.has("orchestration_v2_projection_provider_threads"));
}

function sourceAt(dbPath, stateRoot, explicit) {
  return { dbPath, stateRoot, explicit };
}

/**
 * 从显式位置解析 T3 数据源：接受 SQLite 文件、状态目录，或状态目录下的 `userdata`。
 * 命中即代表「独占路由」，不再探测原生目录。
 */
export function resolveT3SourceFromLocation(location) {
  if (!location) return null;
  const resolved = path.resolve(expandPath(location));
  if (!existsSync(resolved)) return null;
  try {
    const stat = statSync(resolved);
    if (stat.isFile()) {
      if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
      return detectT3SchemaDialect(resolved)
        ? sourceAt(resolved, path.dirname(resolved), true)
        : null;
    }
    if (!stat.isDirectory()) return null;
    for (const stateRoot of [resolved, path.join(resolved, "userdata")]) {
      for (const name of ["statev2.sqlite", "state.sqlite"]) {
        const candidate = path.join(stateRoot, name);
        if (detectT3SchemaDialect(candidate)) return sourceAt(candidate, stateRoot, true);
      }
    }
  } catch {}
  return null;
}

/** 默认原生作用域下自动发现本机 T3 生产状态目录，`ASSETIWEAVE_T3CODE_HOME` 可覆写。 */
export function resolveDefaultT3Source() {
  const envHome = process.env.ASSETIWEAVE_T3CODE_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    if (existsSync(resolved)) {
      if (isRegularFile(resolved)) {
        return detectT3SchemaDialect(resolved)
          ? sourceAt(resolved, path.dirname(resolved), false)
          : null;
      }
      for (const name of ["statev2.sqlite", "state.sqlite"]) {
        const candidate = path.join(resolved, name);
        if (detectT3SchemaDialect(candidate)) return sourceAt(candidate, resolved, false);
      }
    }
    return null;
  }
  const prodRoot = path.join(homedir(), ".t3", "userdata");
  const prodDb = path.join(prodRoot, "statev2.sqlite");
  return detectT3SchemaDialect(prodDb) ? sourceAt(prodDb, prodRoot, false) : null;
}

function realpathOrResolve(value) {
  try {
    return realpathSync(value);
  } catch {
    return path.resolve(value);
  }
}

/**
 * 判断当前数据源位置是否处于「默认原生作用域」：
 * 未显式指定位置，或显式指向默认 `~/.codex`。只有默认作用域才允许探测宿主机 T3 状态目录。
 */
export function isDefaultCodexScope(location) {
  if (!location) return true;
  const resolved = realpathOrResolve(expandPath(location));
  const defaultHome = realpathOrResolve(path.join(homedir(), ".codex"));
  return resolved === defaultHome;
}

export function defaultCodexHome() {
  return path.join(homedir(), ".codex");
}
