import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, getHomeDir } from "../../lib/paths.mjs";
import { listTables } from "../../lib/sqlite.mjs";

const SCHEMA_DIALECTS = [
  {
    name: "v2",
    matches(tables) {
      return tables.has("orchestration_v2_projection_threads")
        && (tables.has("orchestration_v2_projection_provider_turns")
          || tables.has("orchestration_v2_projection_provider_threads"));
    },
  },
];

export function detectT3CodeSchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return null;
  try {
    if (!statSync(dbPath).isFile()) return null;
  } catch {
    return null;
  }
  const tables = listTables(dbPath);
  for (const dialect of SCHEMA_DIALECTS) {
    if (dialect.matches(tables)) return { dialect, tables };
  }
  return null;
}

export function resolveT3CodeSourceFromLocation(location) {
  if (!location) return null;
  const resolved = path.resolve(expandPath(location));
  if (!existsSync(resolved)) return null;
  try {
    const stat = statSync(resolved);
    if (stat.isFile()) {
      if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
      if (detectT3CodeSchemaDialect(resolved)) {
        return { dbPath: resolved, stateRoot: path.dirname(resolved), explicit: true };
      }
      return null;
    }
    if (stat.isDirectory()) {
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: resolved, explicit: true };
        }
      }
      const nestedUserdata = path.join(resolved, "userdata");
      for (const candidateDb of [
        path.join(nestedUserdata, "statev2.sqlite"),
        path.join(nestedUserdata, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: nestedUserdata, explicit: true };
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
          return { dbPath: resolved, stateRoot: path.dirname(resolved), explicit: false };
        }
      } catch {}
      for (const candidateDb of [
        path.join(resolved, "statev2.sqlite"),
        path.join(resolved, "state.sqlite"),
      ]) {
        if (detectT3CodeSchemaDialect(candidateDb)) {
          return { dbPath: candidateDb, stateRoot: resolved, explicit: false };
        }
      }
    }
    return null;
  }

  const prodRoot = path.join(getHomeDir(), ".t3", "userdata");
  const prodDb = path.join(prodRoot, "statev2.sqlite");
  if (detectT3CodeSchemaDialect(prodDb)) {
    return { dbPath: prodDb, stateRoot: prodRoot, explicit: false };
  }
  return null;
}
