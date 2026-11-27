import { existsSync, readFileSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";

function readJsonFile(filePath) {
  try {
    return JSON.parse(readFileSync(filePath, "utf8"));
  } catch {
    return null;
  }
}

/**
 * T3 状态目录缺失时仍然读取宿主机 settings.json：多账号覆盖只来自实例配置，
 * 绝不读取当前 AssetIWeave 进程的环境变量。
 */
export function resolveOpencodeSettingsRoot(stateRoot = null) {
  if (stateRoot) return stateRoot;
  const envHome = process.env.ASSETIWEAVE_T3CODE_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    try {
      if (statSync(resolved).isFile()) return path.dirname(resolved);
    } catch {}
    return resolved;
  }
  return path.join(homedir(), ".t3", "userdata");
}

export function defaultOpencodeDbPath() {
  return path.join(homedir(), ".local", "share", "opencode", "opencode.db");
}

function environmentValue(environment, name) {
  if (!Array.isArray(environment)) return null;
  for (const entry of environment) {
    if (!entry || typeof entry !== "object") continue;
    if (String(entry.name ?? "") !== name) continue;
    const value = typeof entry.value === "string" ? entry.value.trim() : "";
    if (value) return value;
  }
  return null;
}

function normalizeDbPath(dbPath) {
  const resolved = path.resolve(expandPath(dbPath));
  try {
    return realpathSync(resolved);
  } catch {
    return resolved;
  }
}

/**
 * 聚合所有 opencode 实例的数据目录：唯一可用的来源是实例 `environment` 里的
 * `XDG_DATA_HOME`（数据库位于 `$XDG_DATA_HOME/opencode/opencode.db`）。
 * 绝大多数用户没有覆盖，此时退化为默认单库 `~/.local/share/opencode/opencode.db`。
 */
export function collectOpencodeDataDbs(stateRoot = null) {
  const candidates = [defaultOpencodeDbPath()];
  const settingsRoot = resolveOpencodeSettingsRoot(stateRoot);
  const settings = readJsonFile(path.join(settingsRoot, "settings.json"));
  for (const entry of Object.values(settings?.providerInstances ?? {})) {
    if (!entry || typeof entry !== "object") continue;
    if (String(entry.driver ?? "").toLowerCase() !== "opencode") continue;
    if (entry.enabled === false) continue;
    const envValues = Array.isArray(entry.environment) ? entry.environment : [];
    const dataHome = environmentValue(envValues, "XDG_DATA_HOME");
    if (!dataHome) continue;
    candidates.push(path.join(expandPath(dataHome), "opencode", "opencode.db"));
  }

  const seen = new Set();
  const dbs = [];
  for (const candidate of candidates) {
    const normalized = normalizeDbPath(candidate);
    if (seen.has(normalized)) continue;
    seen.add(normalized);
    if (!existsSync(normalized)) continue;
    try {
      if (!statSync(normalized).isFile()) continue;
    } catch {
      continue;
    }
    dbs.push(normalized);
  }
  return dbs;
}
