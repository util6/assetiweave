/**
 * @file Declarative T3 Code binding metadata & multi-account Claude Code root discovery.
 * Zero copies of wrappers/t3code/; claiming & stitching are delegated to wrappers/t3code/.
 */
import {
  basenameOf,
  collectJsonlFiles,
  dirnameOf,
  isSubagentSessionPath,
  joinPath,
  safeStat,
} from "../fields.mjs";

export const t3codeBinding = Object.freeze({
  driverId: "claude-code",
  providerNames: ["claude", "claudeAgent"],
  driverNames: ["claude", "claudeAgent"],
  instanceIds: [],
  homeEnvKeys: ["CLAUDE_CONFIG_DIR"],
  preferThreadNativeId: true,
});

const DRIVER_VALUES = new Set(["claude", "claude-code", "claudeagent"]);
const T3_DB_NAMES = ["statev2.sqlite", "state.sqlite"];

function readJsonFile(host, filePath) {
  if (!safeStat(host, filePath)?.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(filePath));
  } catch {
    return null;
  }
}

function envValue(environment, name) {
  if (!Array.isArray(environment)) return null;
  for (const entry of environment) {
    if (String(entry?.name ?? "").toUpperCase() !== name) continue;
    if (typeof entry?.value === "string" && entry.value.trim()) return entry.value.trim();
  }
  return null;
}

export function normalizeNativeSessionId(raw) {
  const text = String(raw ?? "").trim().toLowerCase();
  return text || null;
}

export function resolveSessionRoot(host, dir) {
  if (!dir || typeof dir !== "string" || !dir.trim()) return null;
  const absolute = host.path.normalize(host.path.expandHome(dir.trim()));
  const st = safeStat(host, absolute);
  if (!st || !st.isDir) return null;
  for (const candidate of [
    joinPath(absolute, "projects"),
    joinPath(absolute, ".claude", "projects"),
  ]) {
    if (safeStat(host, candidate)?.isDir) return candidate;
  }
  return absolute;
}

export function isExplicitT3StateSource(host, location) {
  if (!location || typeof location !== "string" || !location.trim()) return null;
  const resolved = host.path.normalize(host.path.expandHome(location.trim()));
  const st = safeStat(host, resolved);
  if (!st) return null;
  if (st.isFile && /\.(?:sqlite|sqlite3|db)$/i.test(resolved)) {
    return dirnameOf(resolved);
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

export function discoverClaudeInstances(host, stateRoot) {
  if (!stateRoot) return [];
  const settings = readJsonFile(host, joinPath(stateRoot, "settings.json"));
  const instances = [];
  for (const [instanceId, entry] of Object.entries(settings?.providerInstances ?? {})) {
    const driver = String(entry?.driver ?? "").trim().toLowerCase();
    if (!DRIVER_VALUES.has(driver) || entry?.enabled === false) continue;
    const dirs = [
      entry?.config?.homePath,
      entry?.homePath,
      entry?.config?.configDir,
      envValue(entry?.environment, "CLAUDE_CONFIG_DIR"),
      envValue(entry?.config?.environment, "CLAUDE_CONFIG_DIR"),
    ].filter((d) => typeof d === "string" && d.trim());
    let sessionRoot = null;
    for (const dir of dirs) {
      sessionRoot = resolveSessionRoot(host, dir);
      if (sessionRoot) break;
    }
    if (sessionRoot) {
      instances.push({ instanceId, sessionRoot });
    }
  }
  return instances;
}

export function resolveCandidateNativeRoots(host, source, explicitStateRoot = null) {
  const roots = [];
  const seen = new Set();
  const add = (dir) => {
    const resolved = resolveSessionRoot(host, dir);
    if (!resolved || seen.has(resolved)) return;
    seen.add(resolved);
    roots.push(resolved);
  };

  const config = source?.config && typeof source.config === "object" ? source.config : {};
  const t3Root = explicitStateRoot
    ?? (typeof config.t3code_home === "string" ? isExplicitT3StateSource(host, config.t3code_home) : null)
    ?? (config.include_default_roots !== false && (!source?.location || host.path.normalize(host.path.expandHome(source.location)).startsWith(host.path.normalize(host.path.expandHome("~/.claude"))))
      ? isExplicitT3StateSource(host, "~/.t3/userdata")
      : null);

  if (source?.location && !explicitStateRoot) {
    add(source.location);
  }
  if (typeof config.claude_config_dir === "string") add(config.claude_config_dir);
  if (typeof config.projects_dir === "string") add(config.projects_dir);
  if (Array.isArray(config.native_roots)) {
    for (const entry of config.native_roots) add(entry);
  }
  const instances = discoverClaudeInstances(host, t3Root);
  for (const instance of instances) add(instance.sessionRoot);

  if (config.include_default_roots === true || (!source?.location && config.include_default_roots !== false) || (explicitStateRoot !== null && config.include_default_roots !== false)) {
    add("~/.claude");
  }
  return { roots, instances };
}

export function locateNativeSessionFile(host, nativeSessionId, source, explicitStateRoot = null, providerInstanceId = null) {
  const key = normalizeNativeSessionId(nativeSessionId);
  if (!key) return null;
  const { roots, instances } = resolveCandidateNativeRoots(host, source, explicitStateRoot);
  const orderedRoots = [];
  if (providerInstanceId) {
    const match = instances.find((inst) => inst.instanceId === providerInstanceId);
    if (match) orderedRoots.push(match.sessionRoot);
  }
  for (const root of roots) {
    if (!orderedRoots.includes(root)) orderedRoots.push(root);
  }
  for (const root of orderedRoots) {
    for (const filePath of collectJsonlFiles(host, root)) {
      if (isSubagentSessionPath(filePath)) continue;
      if (normalizeNativeSessionId(basenameOf(filePath, ".jsonl")) === key) {
        return filePath;
      }
    }
  }
  return null;
}
