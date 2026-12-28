/**
 * @file OpenCode-specific T3 Code binding descriptor and multi-account DB discovery.
 * Uses only `host.fs` and `host.path` (zero node:* imports, zero process.env reads).
 * Keeps OpenCode's `OPENCODE_DATA_DIR` / `XDG_DATA_HOME` / `OPENCODE_DB` path rule inside the driver.
 */

export const OPENCODE_T3CODE_BINDING = Object.freeze({
  driverId: "opencode",
  providerNames: ["opencode"],
  driverNames: ["opencode"],
  instanceIds: [],
  homeEnvKeys: ["OPENCODE_DATA_DIR", "XDG_DATA_HOME"],
  preferThreadNativeId: true,
});

let rememberedSource = null;

function joinPath(dir, name) {
  const clean = String(dir ?? "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : String(name ?? "");
}

function dirnameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(0, idx) || "/" : ".";
}

function isAbsolutePath(value) {
  return value.startsWith("/") || /^[A-Za-z]:[\\/]/.test(value);
}

function safeStat(host, filePath) {
  try {
    return host.fs.stat(filePath);
  } catch {
    return null;
  }
}

function readJsonSafe(host, filePath) {
  const st = safeStat(host, filePath);
  if (!st || !st.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(filePath));
  } catch {
    return null;
  }
}

function normalizeAbsolute(host, rawPath) {
  if (typeof rawPath !== "string" || !rawPath.trim()) return null;
  const expanded = host.path.normalize(host.path.expandHome(rawPath.trim()));
  return isAbsolutePath(expanded) ? expanded : null;
}

function envValues(environment, name) {
  const values = [];
  if (!Array.isArray(environment)) return values;
  for (const entry of environment) {
    if (!entry || typeof entry !== "object") continue;
    if (String(entry.name ?? "") !== name) continue;
    const value = typeof entry.value === "string" ? entry.value.trim() : "";
    if (value) values.push(value);
  }
  return values;
}

function envLast(environment, name) {
  const values = envValues(environment, name);
  return values.length > 0 ? values.at(-1) : null;
}

function dbPathForDataHome(host, dataHome, dbFileName) {
  const name = dbFileName && dbFileName.trim() ? dbFileName.trim() : "opencode.db";
  if (isAbsolutePath(name)) return normalizeAbsolute(host, name);
  return normalizeAbsolute(host, joinPath(joinPath(dataHome, "opencode"), name));
}

export function defaultOpencodeDbPath(host) {
  return normalizeAbsolute(host, "~/.local/share/opencode/opencode.db");
}

export function resolveT3StateRoot(host, source) {
  const configured = typeof source?.config?.t3code_home === "string"
    ? source.config.t3code_home.trim()
    : "";
  if (configured) {
    const resolved = normalizeAbsolute(host, configured);
    if (resolved) {
      const st = safeStat(host, resolved);
      if (st?.isFile) return dirnameOf(resolved);
      if (st?.isDir) {
        const nested = joinPath(resolved, "userdata");
        if (safeStat(host, joinPath(nested, "settings.json"))?.isFile
          || safeStat(host, joinPath(nested, "statev2.sqlite"))?.isFile
          || safeStat(host, joinPath(nested, "state.sqlite"))?.isFile) {
          return nested;
        }
        return resolved;
      }
    }
  }

  const location = normalizeAbsolute(host, source?.location);
  if (location) {
    const st = safeStat(host, location);
    if (st?.isFile && /\.(?:sqlite|sqlite3|db)$/i.test(location)) {
      const parent = dirnameOf(location);
      if (safeStat(host, joinPath(parent, "settings.json"))?.isFile
        || /(?:^|\/)(?:statev2|state)\.sqlite$/i.test(location)) {
        return parent;
      }
    } else if (st?.isDir) {
      for (const candidateRoot of [location, joinPath(location, "userdata")]) {
        if (safeStat(host, joinPath(candidateRoot, "settings.json"))?.isFile
          || safeStat(host, joinPath(candidateRoot, "statev2.sqlite"))?.isFile
          || safeStat(host, joinPath(candidateRoot, "state.sqlite"))?.isFile) {
          return candidateRoot;
        }
      }
    }
  }

  return normalizeAbsolute(host, "~/.t3/userdata");
}

export function isDefaultNativeScope(host, source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  const resolved = normalizeAbsolute(host, rawLocation);
  const defaultDir = normalizeAbsolute(host, "~/.local/share/opencode");
  if (!resolved || !defaultDir) return false;
  return resolved === defaultDir || resolved === joinPath(defaultDir, "opencode.db");
}

/**
 * Aggregate OpenCode SQLite DB paths using OpenCode's real path rule:
 * `<dataHome>/opencode/<OPENCODE_DB ?? "opencode.db">`.
 * Reads `XDG_DATA_HOME`, comma-separated `OPENCODE_DATA_DIR`, and `OPENCODE_DB` from T3 `settings.json`.
 */
export function collectOpencodeDataDbs(host, stateRoot, sourceConfig = null) {
  const candidates = [];

  if (Array.isArray(sourceConfig?.opencode_data_dbs)) {
    for (const entry of sourceConfig.opencode_data_dbs) {
      const resolved = normalizeAbsolute(host, entry);
      if (resolved) candidates.push(resolved);
    }
  }

  const defaultDb = defaultOpencodeDbPath(host);
  if (defaultDb) candidates.push(defaultDb);

  const settings = stateRoot ? readJsonSafe(host, joinPath(stateRoot, "settings.json")) : null;
  for (const entry of Object.values(settings?.providerInstances ?? {})) {
    if (!entry || typeof entry !== "object") continue;
    if (String(entry.driver ?? "").toLowerCase() !== "opencode") continue;
    if (entry.enabled === false) continue;
    const environment = Array.isArray(entry.environment) ? entry.environment : [];
    const dataHomes = [
      ...envValues(environment, "XDG_DATA_HOME"),
      ...envValues(environment, "OPENCODE_DATA_DIR")
        .flatMap((value) => value.split(","))
        .map((value) => value.trim())
        .filter(Boolean),
    ];
    const dbFileName = envLast(environment, "OPENCODE_DB");
    for (const dataHome of dataHomes) {
      const resolved = dbPathForDataHome(host, dataHome, dbFileName);
      if (resolved) candidates.push(resolved);
    }
  }

  const seen = new Set();
  const dbs = [];
  for (const candidate of candidates) {
    if (seen.has(candidate)) continue;
    seen.add(candidate);
    const st = safeStat(host, candidate);
    if (!st || !st.isFile) continue;
    dbs.push(candidate);
  }
  return dbs;
}

export function rememberActiveSource(source) {
  rememberedSource = source && typeof source === "object" ? source : null;
}

export function getRememberedSource() {
  return rememberedSource;
}

function isT3DatabaseFile(host, filePath) {
  try {
    const tables = host.sqlite.query(
      filePath,
      "SELECT name FROM sqlite_master WHERE type = 'table'",
    ).map((r) => r?.name);
    return tables.includes("orchestration_v2_projection_threads");
  } catch {
    return false;
  }
}

export function resolveOpencodeDbPaths(host, source, { forDelegation = false } = {}) {
  const effective = source ?? rememberedSource ?? {};
  const location = normalizeAbsolute(host, effective?.location);

  if (forDelegation) {
    const stateRoot = resolveT3StateRoot(host, effective);
    const aggregated = collectOpencodeDataDbs(host, stateRoot, effective?.config);
    const out = [];
    const seen = new Set();
    const pushIfDb = (candidate) => {
      if (!candidate || seen.has(candidate)) return;
      const st = safeStat(host, candidate);
      if (!st || !st.isFile) return;
      if (isT3DatabaseFile(host, candidate)) return;
      seen.add(candidate);
      out.push(candidate);
    };
    if (location) {
      const st = safeStat(host, location);
      if (st?.isFile) pushIfDb(location);
      else if (st?.isDir) pushIfDb(joinPath(location, "opencode.db"));
    }
    for (const db of aggregated) pushIfDb(db);
    return out;
  }

  if (location && !isDefaultNativeScope(host, effective)) {
    const st = safeStat(host, location);
    if (!st || !st.exists) return [];
    if (st.isFile) {
      if (isT3DatabaseFile(host, location)) return [];
      return [location];
    }
    if (st.isDir) {
      const candidate = joinPath(location, "opencode.db");
      const cst = safeStat(host, candidate);
      if (cst?.isFile && !isT3DatabaseFile(host, candidate)) return [candidate];
      return [];
    }
    return [];
  }

  const stateRoot = resolveT3StateRoot(host, effective);
  return collectOpencodeDataDbs(host, stateRoot, effective?.config);
}
