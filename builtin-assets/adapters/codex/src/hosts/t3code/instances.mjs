import { existsSync, readFileSync, realpathSync } from "node:fs";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";

const CODEX_DRIVER = "codex";

function readJsonFile(filePath) {
  try {
    return JSON.parse(readFileSync(filePath, "utf8"));
  } catch {
    return null;
  }
}

function realpathOrResolve(value) {
  try {
    return realpathSync(value);
  } catch {
    return path.resolve(value);
  }
}

function resolveHome(value) {
  if (typeof value !== "string" || !value.trim()) return null;
  const expanded = expandPath(value.trim());
  return path.isAbsolute(expanded) ? expanded : null;
}

function environmentHome(entry) {
  for (const variable of Array.isArray(entry?.environment) ? entry.environment : []) {
    if (String(variable?.name ?? "").toUpperCase() !== "CODEX_HOME") continue;
    return resolveHome(variable?.value);
  }
  return null;
}

/**
 * 聚合键：优先取 `state_5.sqlite` 的真实路径（影子目录常以软链共享同一个 state 库），
 * 无法解析时退回目录真实路径。确保同一份底层 state 只被扫描一次。
 */
function homeDedupeKey(home) {
  const stateDb = path.join(home, "state_5.sqlite");
  return existsSync(stateDb) ? `db:${realpathOrResolve(stateDb)}` : `dir:${realpathOrResolve(home)}`;
}

function dedupe(homes) {
  const seen = new Set();
  const out = [];
  for (const item of homes) {
    if (!existsSync(item.home)) continue;
    const key = homeDedupeKey(item.home);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(item);
  }
  return out;
}

/**
 * 读取 T3 状态目录下的实例配置，收集本驱动全部账号实例的有效 CODEX_HOME：
 * 主目录 `homePath`、影子目录 `shadowHomePath`，以及实例 `environment.CODEX_HOME` 覆盖。
 */
export function discoverCodexHomes(stateRoot) {
  if (!stateRoot) return [];
  const settings = readJsonFile(path.join(stateRoot, "settings.json"));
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
      environmentHome(entry),
    ];
    for (const candidate of candidates) {
      const home = resolveHome(candidate);
      if (home) homes.push({ instanceId, home });
    }
  }
  return dedupe(homes);
}

export function codexStateDbPath(home) {
  return path.join(home, "state_5.sqlite");
}
