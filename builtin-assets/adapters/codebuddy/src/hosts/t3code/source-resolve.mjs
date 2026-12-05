import { existsSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";
import { detectT3CodeSchemaDialect } from "./schema-db.mjs";

function t3SourceForDb(dbPath, stateRoot, explicit) {
  return { dbPath, stateRoot, explicit };
}

/** 显式指向 T3 状态目录、userdata 子目录或单个 SQLite 文件时独占路由。 */
export function resolveT3CodeSourceFromLocation(location) {
  if (!location) return null;
  const resolved = path.resolve(expandPath(location));
  if (!existsSync(resolved)) return null;
  try {
    const stat = statSync(resolved);
    if (stat.isFile()) {
      if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
      if (detectT3CodeSchemaDialect(resolved)) {
        return t3SourceForDb(resolved, path.dirname(resolved), true);
      }
      return null;
    }
    if (stat.isDirectory()) {
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return t3SourceForDb(candidateDb, resolved, true);
        }
      }
      const nestedUserdata = path.join(resolved, "userdata");
      for (const candidateDb of [
        path.join(nestedUserdata, "statev2.sqlite"),
        path.join(nestedUserdata, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return t3SourceForDb(candidateDb, nestedUserdata, true);
        }
      }
    }
  } catch {}
  return null;
}

export function resolveDefaultT3CodeSource() {
  const envHome = process.env.ASSETIWEAVE_T3CODE_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    if (existsSync(resolved)) {
      try {
        if (statSync(resolved).isFile() && detectT3CodeSchemaDialect(resolved)) {
          return t3SourceForDb(resolved, path.dirname(resolved), false);
        }
      } catch {}
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return t3SourceForDb(candidateDb, resolved, false);
        }
      }
    }
    return null;
  }

  const prodRoot = path.join(homedir(), ".t3", "userdata");
  const prodDb = path.join(prodRoot, "statev2.sqlite");
  if (detectT3CodeSchemaDialect(prodDb)) {
    return t3SourceForDb(prodDb, prodRoot, false);
  }
  return null;
}

/**
 * 仅"默认原生作用域"（live/未指定 kind，且未指定 location 或指向默认 ~/.codebuddy / ~/.workbuddy* 生态目录）
 * 才允许自动探测宿主机 T3 目录；任何其他显式目录/文件都走独立路由判断，绝不在自定义目录场景越界探测 `~/.t3`。
 */
export function isDefaultNativeScope(source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  const home = path.resolve(homedir());
  let resolved = path.resolve(expandPath(rawLocation));
  if (path.basename(resolved) === "projects") {
    resolved = path.dirname(resolved);
  }
  return (
    resolved === path.join(home, ".codebuddy") ||
    resolved === path.join(home, ".workbuddy") ||
    resolved === path.join(home, ".workbuddy-ai")
  );
}
