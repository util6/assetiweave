/**
 * @file Declarative T3 Code binding metadata & multi-account Codex home discovery.
 * Zero copies of `wrappers/t3code/`; claiming & stitching are delegated to `wrappers/t3code/`.
 */
import { dirnameOf, expandPath, joinPath, safeStat } from "../rollout/json-text.mjs";

export const t3codeBinding = Object.freeze({
  driverId: "codex",
  providerNames: ["codex"],
  driverNames: ["codex"],
  instanceIds: [],
  homeEnvKeys: ["CODEX_HOME"],
});

const CODEX_DRIVER = "codex";
const T3_DB_NAMES = ["statev2.sqlite", "state.sqlite"];

function readJsonFile(host, filePath) {
  if (!safeStat(host, filePath)?.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(filePath));
  } catch {
    return null;
  }
}

function environmentHome(host, entry) {
  for (const variable of Array.isArray(entry?.environment) ? entry.environment : []) {
    if (String(variable?.name ?? "").toUpperCase() !== "CODEX_HOME") continue;
    if (typeof variable?.value === "string" && variable.value.trim()) {
      return expandPath(host, variable.value.trim());
    }
  }
  return null;
}

export function isExplicitT3StateSource(host, location) {
  if (!location || typeof location !== "string" || !location.trim()) return null;
  const resolved = expandPath(host, location);
  const st = safeStat(host, resolved);
  if (!st) return null;
  if (st.isFile && /\.(?:sqlite|sqlite3|db)$/i.test(resolved)) {
    try {
      const rows = host.sqlite.query(
        resolved,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'orchestration_v2_projection_threads'",
      );
      if (rows.length > 0) return dirnameOf(resolved);
    } catch {}
    return null;
  }
  if (st.isDir) {
    for (const root of [resolved, joinPath(resolved, "userdata")]) {
      for (const dbName of T3_DB_NAMES) {
        if (safeStat(host, joinPath(root, dbName))?.isFile) {
          return root;
        }
      }
    }
  }
  return null;
}

function dedupeHomes(host, homes) {
  const seen = new Set();
  const out = [];
  for (const item of homes) {
    const resolved = expandPath(host, item.home);
    if (!resolved) continue;
    const st = safeStat(host, resolved);
    if (!st || !st.exists) continue;
    const dbPath = joinPath(resolved, "state_5.sqlite");
    const dbStat = safeStat(host, dbPath);
    // Deduplicate shadow homes referencing the same state_5.sqlite even without realpath():
    // match exact path or identical (size, mtimeMs, row count + latest id) fingerprint.
    let key = `dir:${resolved}`;
    if (dbStat?.isFile) {
      let rowSig = "";
      try {
        const rows = host.sqlite.query(
          dbPath,
          "SELECT COUNT(*) AS cnt, MAX(id) AS max_id FROM threads",
        );
        if (rows[0]) rowSig = `${rows[0].cnt}:${rows[0].max_id ?? ""}`;
      } catch {}
      key = `db:${dbStat.size}:${dbStat.mtimeMs}:${rowSig}`;
    }
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ instanceId: item.instanceId, home: resolved });
  }
  return out;
}

export function discoverCodexHomes(host, stateRoot) {
  if (!stateRoot) return [];
  const settings = readJsonFile(host, joinPath(stateRoot, "settings.json"));
  const homes = [];
  for (const [instanceId, entry] of Object.entries(settings?.providerInstances ?? {})) {
    if (String(entry?.driver ?? "").toLowerCase() !== CODEX_DRIVER) continue;
    if (entry?.enabled === false) continue;
    const config = entry?.config ?? {};
    const candidates = [
      config.homePath,
      config.shadowHomePath,
      entry.homePath,
      entry.shadowHomePath,
      environmentHome(host, entry),
    ];
    for (const candidate of candidates) {
      if (typeof candidate !== "string" || !candidate.trim()) continue;
      const home = expandPath(host, candidate.trim());
      if (home) homes.push({ instanceId, home });
    }
  }
  return dedupeHomes(host, homes);
}

export function resolveCandidateNativeRoots(host, source, explicitStateRoot = null) {
  const candidates = [];
  const config = source?.config && typeof source.config === "object" ? source.config : {};
  const t3Root = explicitStateRoot
    ?? (typeof config.t3code_home === "string" ? isExplicitT3StateSource(host, config.t3code_home) : null)
    ?? (config.include_default_roots !== false && (!source?.location || host.path.normalize(host.path.expandHome(source.location)) === host.path.normalize(host.path.expandHome("~/.codex")))
      ? isExplicitT3StateSource(host, "~/.t3/userdata")
      : null);

  if (source?.location && !explicitStateRoot) {
    candidates.push({ instanceId: null, home: source.location });
  }
  if (typeof config.codex_home === "string") {
    candidates.push({ instanceId: null, home: config.codex_home });
  }
  if (Array.isArray(config.native_roots)) {
    for (const entry of config.native_roots) {
      if (typeof entry === "string" && entry.trim()) {
        candidates.push({ instanceId: null, home: entry });
      }
    }
  }
  const instances = discoverCodexHomes(host, t3Root);
  for (const inst of instances) {
    candidates.push(inst);
  }
  if (
    config.include_default_roots === true
    || (!source?.location && config.include_default_roots !== false)
  ) {
    candidates.push({ instanceId: null, home: "~/.codex" });
  }
  const deduped = dedupeHomes(host, candidates);
  return {
    roots: deduped.map((item) => item.home),
    instances,
  };
}
