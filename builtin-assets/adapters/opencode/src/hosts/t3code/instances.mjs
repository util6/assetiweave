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

function environmentValues(environment, name) {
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

function environmentValue(environment, name) {
  const values = environmentValues(environment, name);
  return values.length > 0 ? values.at(-1) : null;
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
 * 按 opcode 真实解析规则拼数据库路径：
 * `path.resolve(dataHome, "opencode", env.OPENCODE_DB ?? "opencode.db")`。
 * 因此 `OPENCODE_DB` 是数据库文件名（也允许相对子路径或绝对路径），不是数据根。
 */
function dbPathFor(dataHome, dbFileName) {
  return path.resolve(expandPath(dataHome), "opencode", dbFileName || "opencode.db");
}

/**
 * 聚合所有 opencode 实例的数据目录与数据库路径：
 * - `XDG_DATA_HOME`：数据根；
 * - `OPENCODE_DATA_DIR`：逗号分隔的数据根列表；
 * - `OPENCODE_DB`：数据库文件名，最终路径按 `dataHome/opencode/<name>` 解析。
 * 三者均来自实例 `environment`，绝不读取当前 AssetIWeave 进程环境。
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
    const dataHomes = [
      ...environmentValues(envValues, "XDG_DATA_HOME"),
      ...environmentValues(envValues, "OPENCODE_DATA_DIR")
        .flatMap((value) => value.split(","))
        .map((value) => value.trim())
        .filter(Boolean),
    ];
    const dbFileName = environmentValue(envValues, "OPENCODE_DB");
    for (const dataHome of dataHomes) candidates.push(dbPathFor(dataHome, dbFileName));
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
