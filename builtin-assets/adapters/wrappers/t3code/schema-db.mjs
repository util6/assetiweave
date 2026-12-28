/**
 * @file Read-only SQLite access and T3 Code state directory / DB dialect resolution via `host`.
 */

const THREADS_TABLE = "orchestration_v2_projection_threads";
const CANDIDATE_DB_NAMES = ["statev2.sqlite", "state.sqlite"];

function joinPath(dir, name) {
  const clean = String(dir || "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : name;
}

function dirnameOf(filePath) {
  const unified = String(filePath || "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(0, idx) || "/" : ".";
}

const _warnedSandboxPaths = new Set();

function warnIfSandboxDenied(host, filePath, err) {
  const msg = String(err?.message ?? err ?? "");
  if (!msg.includes("escapes allowed roots")) return;
  const key = `${filePath}\0${msg}`;
  if (_warnedSandboxPaths.has(key)) return;
  _warnedSandboxPaths.add(key);
  host?.warn?.(`t3code sandbox denied path ${filePath}: ${msg}`);
}

function safeStat(host, filePath) {
  try {
    return host.fs.stat(filePath);
  } catch (err) {
    warnIfSandboxDenied(host, filePath, err);
    return null;
  }
}

export function queryAll(host, dbPath, sql, params = []) {
  if (!dbPath) return [];
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return [];
  try {
    return host.sqlite.query(dbPath, sql, params) || [];
  } catch (err) {
    warnIfSandboxDenied(host, dbPath, err);
    return [];
  }
}

const _tablesCache = new Map();
const _columnsCache = new Map();

function dbCacheKey(host, dbPath) {
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return null;
  return `${dbPath}\0${st.size ?? 0}\0${st.mtimeMs ?? 0}`;
}

export function listTables(host, dbPath) {
  const key = dbCacheKey(host, dbPath);
  if (key && _tablesCache.has(key)) return _tablesCache.get(key);
  const result = new Set(
    queryAll(host, dbPath, "SELECT name FROM sqlite_master WHERE type='table';")
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
  if (key) _tablesCache.set(key, result);
  return result;
}

export function tableColumns(host, dbPath, tableName) {
  if (!/^[A-Za-z0-9_]+$/.test(String(tableName ?? ""))) return new Set();
  const baseKey = dbCacheKey(host, dbPath);
  const key = baseKey ? `${baseKey}\0${tableName}` : null;
  if (key && _columnsCache.has(key)) return _columnsCache.get(key);
  const result = new Set(
    queryAll(host, dbPath, `PRAGMA table_info(${tableName});`)
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
  if (key) _columnsCache.set(key, result);
  return result;
}

export function jsonAt(qualifiedColumn, jsonPath) {
  return `(CASE WHEN json_valid(${qualifiedColumn}) THEN json_extract(${qualifiedColumn}, '${jsonPath}') END)`;
}

export function columnOrNull(columns, name, alias = name, qualifier = "t") {
  return columns.has(name) ? `${qualifier}.${name} AS ${alias}` : `NULL AS ${alias}`;
}

export function detectT3CodeSchemaDialect(host, dbPath) {
  if (!dbPath) return null;
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return null;
  const tables = listTables(host, dbPath);
  if (
    tables.has(THREADS_TABLE) &&
    (tables.has("orchestration_v2_projection_provider_turns") ||
      tables.has("orchestration_v2_projection_provider_threads"))
  ) {
    return { dialect: "v2", tables };
  }
  return null;
}

/**
 * Resolve an explicit T3 Code SQLite path, state directory, or parent directory containing `userdata/`.
 */
export function resolveT3CodeSourceFromLocation(host, location) {
  if (!location || typeof location !== "string" || !location.trim()) return null;
  const resolved = host.path.normalize(host.path.expandHome(location.trim()));
  const st = safeStat(host, resolved);
  if (!st || !st.exists) return null;

  if (st.isFile) {
    if (!/\.(?:sqlite|sqlite3|db)$/i.test(resolved)) return null;
    return detectT3CodeSchemaDialect(host, resolved)
      ? { dbPath: resolved, stateRoot: dirnameOf(resolved), explicit: true }
      : null;
  }
  if (!st.isDir) return null;

  for (const stateRoot of [resolved, joinPath(resolved, "userdata")]) {
    for (const dbName of CANDIDATE_DB_NAMES) {
      const candidate = joinPath(stateRoot, dbName);
      if (detectT3CodeSchemaDialect(host, candidate)) {
        return { dbPath: candidate, stateRoot, explicit: true };
      }
    }
  }
  return null;
}

export function resolveDefaultT3CodeSource(host, sourceConfig = null) {
  const configured = typeof sourceConfig?.t3code_home === "string"
    ? sourceConfig.t3code_home.trim()
    : "";
  if (configured) {
    const found = resolveT3CodeSourceFromLocation(host, configured);
    return found ? { ...found, explicit: false } : null;
  }

  const prodRoot = host.path.normalize(host.path.expandHome("~/.t3/userdata"));
  for (const dbName of CANDIDATE_DB_NAMES) {
    const candidate = joinPath(prodRoot, dbName);
    if (detectT3CodeSchemaDialect(host, candidate)) {
      return { dbPath: candidate, stateRoot: prodRoot, explicit: false };
    }
  }
  return null;
}

export function resolveT3CodeSource(host, source, binding) {
  const fromLocation = resolveT3CodeSourceFromLocation(host, source?.location);
  if (fromLocation) return fromLocation;
  if (binding?.isDefaultNativeScope && !binding.isDefaultNativeScope(host, source)) {
    return null;
  }
  return resolveDefaultT3CodeSource(host, source?.config);
}
