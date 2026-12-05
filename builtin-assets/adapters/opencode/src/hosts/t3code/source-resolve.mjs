import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";
import { listTables } from "../../lib/sqlite.mjs";

const THREADS = "orchestration_v2_projection_threads";

function sourceFor(dbPath, stateRoot, explicit) {
  return { dbPath, stateRoot, explicit };
}

export function detectT3CodeSchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return null;
  try {
    if (!statSync(dbPath).isFile()) return null;
  } catch {
    return null;
  }
  try {
    const tables = listTables(dbPath);
    if (tables.has(THREADS)
      && (tables.has("orchestration_v2_projection_provider_turns")
        || tables.has("orchestration_v2_projection_provider_threads"))) {
      return { dbPath, tables };
    }
  } catch {
    return null;
  }
  return null;
}

function t3CandidateDbs(root) {
  return [
    path.join(root, "statev2.sqlite"),
    path.join(root, "state.sqlite"),
  ];
}

/** 显式指向 T3 状态目录、其 userdata 子目录或单个 SQLite 文件时独占路由。 */
export function resolveT3CodeSourceFromLocation(location) {
  if (!location) return null;
  const resolved = path.resolve(expandPath(location));
  if (!existsSync(resolved)) return null;
  try {
    const stat = statSync(resolved);
    if (stat.isFile()) {
      if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
      return detectT3CodeSchemaDialect(resolved)
        ? sourceFor(resolved, path.dirname(resolved), true)
        : null;
    }
    if (stat.isDirectory()) {
      for (const candidate of t3CandidateDbs(resolved)) {
        if (detectT3CodeSchemaDialect(candidate)) return sourceFor(candidate, resolved, true);
      }
      const nested = path.join(resolved, "userdata");
      for (const candidate of t3CandidateDbs(nested)) {
        if (detectT3CodeSchemaDialect(candidate)) return sourceFor(candidate, nested, true);
      }
    }
  } catch {}
  return null;
}

export function resolveDefaultT3CodeSource() {
  const envHome = process.env.ASSETIWEAVE_T3CODE_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    if (!existsSync(resolved)) return null;
    try {
      if (statSync(resolved).isFile() && detectT3CodeSchemaDialect(resolved)) {
        return sourceFor(resolved, path.dirname(resolved), false);
      }
    } catch {}
    for (const candidate of t3CandidateDbs(resolved)) {
      if (detectT3CodeSchemaDialect(candidate)) return sourceFor(candidate, resolved, false);
    }
    return null;
  }
  const prodRoot = path.join(expandPath("~"), ".t3", "userdata");
  for (const candidate of t3CandidateDbs(prodRoot)) {
    if (detectT3CodeSchemaDialect(candidate)) return sourceFor(candidate, prodRoot, false);
  }
  return null;
}

/**
 * 只有默认原生作用域（live / 未指定 kind，且未指定 location 或指向默认 ~/.local/share/opencode[/opencode.db]）
 * 才允许自动探测宿主机 T3 目录；任意其他显式目录/文件都走独占判断，绝不在自定义目录场景越界探测 `~/.t3`。
 */
export function isDefaultNativeScope(source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  const resolved = path.resolve(expandPath(rawLocation));
  const defaultDir = path.resolve(path.join(expandPath("~"), ".local", "share", "opencode"));
  return resolved === defaultDir || resolved === path.join(defaultDir, "opencode.db");
}
