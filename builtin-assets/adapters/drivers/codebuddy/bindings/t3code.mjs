/**
 * @file Declarative T3 Code binding metadata & Cockpit isolated WorkBuddy/CodeBuddy discovery.
 * Zero copies of wrappers/t3code/; claiming & stitching are delegated to wrappers/t3code/.
 */
import {
  dirnameOf,
  joinPath,
  safeListDir,
  safeStat,
} from "../messages.mjs";

export const t3codeBinding = Object.freeze({
  driverId: "codebuddy",
  providerNames: ["acpRegistry"],
  driverNames: ["acpRegistry"],
  instanceIds: ["workbuddy", "codebuddy"],
  homeEnvKeys: ["WORKBUDDY_CONFIG_DIR", "CODEBUDDY_CONFIG_DIR"],
});

const T3_DB_NAMES = ["statev2.sqlite", "state.sqlite"];
const UUID_FILE_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const NOISE_DIR_SEGMENTS = new Set([
  "traces", "tasks", "sessions", "logs", "file-history", "shell-snapshots", "subagents", "subagent",
]);

function readJsonFile(host, filePath) {
  if (!safeStat(host, filePath)?.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(filePath));
  } catch {
    return null;
  }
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

function isAcpInstance(entry) {
  const driver = String(entry?.driver ?? "").toLowerCase();
  if (driver && driver !== "acpregistry") return false;
  const commandPath = String(entry?.config?.commandPath ?? "");
  const args = Array.isArray(entry?.config?.commandArgs) ? entry.config.commandArgs : [];
  const hay = [commandPath, ...args, entry?.displayName].filter(Boolean).join(" ").toLowerCase();
  if (hay.includes("/providers/cockpit/")) return true;
  return /workbuddy|codebuddy/.test(hay);
}

function resolveInstanceDir(host, stateRoot, entry, fallbackId) {
  const args = Array.isArray(entry?.config?.commandArgs) ? entry.config.commandArgs : [];
  for (const arg of args) {
    if (typeof arg === "string" && arg.includes("/providers/cockpit/")) {
      return dirnameOf(arg);
    }
  }
  const cockpitRoot = joinPath(stateRoot, "providers", "cockpit");
  if (!safeStat(host, cockpitRoot)?.isDir) return null;
  for (const driverDir of safeListDir(host, cockpitRoot)) {
    if (!driverDir.isDir) continue;
    const candidate = joinPath(driverDir.path, fallbackId);
    if (safeStat(host, candidate)?.isDir) return candidate;
  }
  return null;
}

function classifyPlatform({ binding, instanceDir, entry, instanceId }) {
  const bindingPlatform = String(
    binding?.platform ?? binding?.providerPlatform ?? binding?.client ?? "",
  ).trim().toLowerCase();
  if (bindingPlatform === "workbuddy" || bindingPlatform === "codebuddy") return bindingPlatform;
  const hay = [bindingPlatform, binding?.displayName, instanceId, instanceDir, entry?.displayName, entry?.config?.commandPath]
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
  if (hay.includes("workbuddy")) return "workbuddy";
  if (hay.includes("codebuddy")) return "codebuddy";
  return null;
}

function resolveProfileDir(host, instanceDir) {
  const defaultProfile = joinPath(instanceDir, "profile");
  if (safeStat(host, defaultProfile)?.isDir) return defaultProfile;
  const launchPath = joinPath(instanceDir, "launch.cjs");
  if (safeStat(host, launchPath)?.isFile) {
    try {
      const launch = host.fs.readText(launchPath);
      const match = launch.match(/(?:WORKBUDDY|CODEBUDDY)_CONFIG_DIR\s*=\s*[^"'\n]*["']([^"']+)["']/);
      if (match?.[1]) {
        const value = match[1].trim();
        const resolved = value.startsWith("/") ? value : host.path.normalize(joinPath(instanceDir, value));
        if (safeStat(host, resolved)?.isDir) return resolved;
      }
    } catch {}
  }
  return null;
}

const _instancesCache = new Map();
const _profileIndexCache = new Map();

export function discoverInstances(host, stateRoot) {
  if (!stateRoot) return [];
  const settingsPath = joinPath(stateRoot, "settings.json");
  const settingsStat = safeStat(host, settingsPath);
  const cockpitRoot = joinPath(stateRoot, "providers", "cockpit");
  const cockpitStat = safeStat(host, cockpitRoot);
  const cacheKey = `${stateRoot}\0${settingsStat?.size ?? 0}\0${settingsStat?.mtimeMs ?? 0}\0${cockpitStat?.mtimeMs ?? 0}`;
  if (_instancesCache.has(cacheKey)) return _instancesCache.get(cacheKey);
  const instances = new Map();
  const register = (instanceId, instanceDir, entry = null, driverKey = null) => {
    if (!instanceId || !instanceDir || instances.has(instanceId)) return;
    if (!safeStat(host, instanceDir)?.isDir) return;
    const binding = readJsonFile(host, joinPath(instanceDir, "binding-meta.json"));
    const platform = classifyPlatform({ binding, instanceDir, entry, instanceId: `${instanceId} ${driverKey ?? ""}` });
    if (!platform) return;
    const profileDir = resolveProfileDir(host, instanceDir);
    if (!profileDir) return;
    instances.set(instanceId, { instanceId, platform, instanceDir, profileDir });
  };

  const settings = readJsonFile(host, settingsPath);
  for (const [instanceId, entry] of Object.entries(settings?.providerInstances ?? {})) {
    if (!isAcpInstance(entry)) continue;
    const dir = resolveInstanceDir(host, stateRoot, entry, instanceId);
    if (dir) register(instanceId, dir, entry);
  }

  if (cockpitStat?.isDir) {
    for (const driverDir of safeListDir(host, cockpitRoot)) {
      if (!driverDir.isDir) continue;
      for (const instDir of safeListDir(host, driverDir.path)) {
        if (!instDir.isDir) continue;
        register(instDir.name, instDir.path, null, driverDir.name);
      }
    }
  }

  const list = [...instances.values()].sort((a, b) => a.instanceId.localeCompare(b.instanceId));
  _instancesCache.set(cacheKey, list);
  return list;
}

function hasNoiseSegment(filePath) {
  return String(filePath ?? "").replace(/\\/g, "/").split("/").some((seg) => NOISE_DIR_SEGMENTS.has(seg.toLowerCase()));
}

function indexProfile(host, profileDir) {
  const projectsDir = joinPath(profileDir, "projects");
  const projStat = safeStat(host, projectsDir);
  if (!projStat?.isDir) return new Map();
  const cacheKey = `${projectsDir}\0${projStat.mtimeMs ?? 0}`;
  if (_profileIndexCache.has(cacheKey)) return _profileIndexCache.get(cacheKey);
  const index = new Map();
  for (const projectEntry of safeListDir(host, projectsDir)) {
    if (!projectEntry.isDir) continue;
    for (const entry of safeListDir(host, projectEntry.path)) {
      if (!entry.isFile || !entry.name.endsWith(".jsonl") || entry.name.endsWith(".ndjson")) continue;
      const sessionId = entry.name.slice(0, -".jsonl".length);
      if (!UUID_FILE_RE.test(sessionId)) continue;
      if (hasNoiseSegment(entry.path)) continue;
      const key = sessionId.toLowerCase();
      if (!index.has(key)) index.set(key, entry.path);
    }
  }
  _profileIndexCache.set(cacheKey, index);
  return index;
}

export function locateNativeSession(host, nativeSessionId, source, explicitStateRoot = null, providerInstanceId = null) {
  const key = String(nativeSessionId ?? "").trim().toLowerCase();
  if (!key) return null;
  const config = source?.config && typeof source.config === "object" ? source.config : {};
  const stateRoot = explicitStateRoot
    ?? (typeof config.t3code_home === "string" ? isExplicitT3StateSource(host, config.t3code_home) : null)
    ?? (config.include_default_roots !== false && (!source?.location || /^~\/(?:\.codebuddy|\.workbuddy)/.test(String(source.location).trim()) || host.path.normalize(host.path.expandHome(source.location)).startsWith(host.path.normalize(host.path.expandHome("~/.codebuddy"))))
      ? isExplicitT3StateSource(host, "~/.t3/userdata")
      : null);

  const instances = discoverInstances(host, stateRoot);
  const ordered = [];
  if (providerInstanceId) {
    const direct = instances.find((inst) => inst.instanceId === providerInstanceId);
    if (direct) ordered.push(direct);
  }
  for (const inst of instances) {
    if (!ordered.includes(inst)) ordered.push(inst);
  }
  for (const inst of ordered) {
    const hit = indexProfile(host, inst.profileDir).get(key);
    if (hit) return { filePath: hit, platform: inst.platform };
  }

  // Fallback to explicit config roots or source.location if non-T3.
  const extraRoots = [];
  if (source?.location && !explicitStateRoot) extraRoots.push(source.location);
  for (const k of ["workbuddy_home", "codebuddy_home", "projects_dir"]) {
    if (typeof config[k] === "string" && config[k].trim()) extraRoots.push(config[k].trim());
  }
  for (const root of extraRoots) {
    const normalized = host.path.normalize(host.path.expandHome(root));
    const hit = indexProfile(host, normalized).get(key);
    if (hit) {
      return { filePath: hit, platform: hit.toLowerCase().includes("workbuddy") ? "workbuddy" : "codebuddy" };
    }
  }
  return null;
}
