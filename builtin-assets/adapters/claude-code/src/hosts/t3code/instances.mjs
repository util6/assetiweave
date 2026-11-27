/**
 * @file Claude Code 多账号配置目录聚合：读取 T3 settings.json 的实例配置并按真实路径去重。
 */
import { existsSync, readFileSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { expandPath } from "../../lib/paths.mjs";

const DRIVER_VALUES = new Set(["claude", "claude-code"]);

function readJsonFile(filePath) {
  try {
    return JSON.parse(readFileSync(filePath, "utf8"));
  } catch {
    return null;
  }
}

function canonicalPath(value) {
  try {
    return realpathSync(value);
  } catch {
    return path.resolve(value);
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

/**
 * 把配置目录归一为「实际承载 `<project>/<session>.jsonl` 的根」。
 * 依次尝试 `<dir>/projects`、`<dir>/.claude/projects` 与目录自身，全部以 existsSync 判定。
 */
export function resolveSessionRoot(dir) {
  if (!dir || typeof dir !== "string") return null;
  const absolute = path.resolve(expandPath(dir));
  if (!existsSync(absolute)) return null;
  try {
    if (!statSync(absolute).isDirectory()) return null;
  } catch {
    return null;
  }
  for (const candidate of [
    path.join(absolute, "projects"),
    path.join(absolute, ".claude", "projects"),
  ]) {
    if (existsSync(candidate)) return canonicalPath(candidate);
  }
  if (path.basename(absolute) === "projects") return canonicalPath(absolute);
  return canonicalPath(absolute);
}

function defaultSessionRoot() {
  return resolveSessionRoot(path.join(homedir(), ".claude"));
}

function isClaudeInstance(entry) {
  const driver = String(entry?.driver ?? "").trim().toLowerCase();
  return DRIVER_VALUES.has(driver);
}

function candidateDirs(entry) {
  const dirs = [];
  const push = (value) => {
    if (typeof value === "string" && value.trim()) dirs.push(value.trim());
  };
  push(entry?.config?.homePath);
  push(entry?.homePath);
  push(entry?.config?.configDir);
  push(envValue(entry?.environment, "CLAUDE_CONFIG_DIR"));
  push(envValue(entry?.config?.environment, "CLAUDE_CONFIG_DIR"));
  return dirs;
}

/**
 * 收集本驱动全部启用实例的有效数据根目录。无显式目录的实例回落到默认 `~/.claude`。
 */
export function discoverClaudeInstances(stateRoot) {
  const instances = new Map();
  const settings = stateRoot ? readJsonFile(path.join(stateRoot, "settings.json")) : null;
  for (const [instanceId, entry] of Object.entries(settings?.providerInstances ?? {})) {
    if (!isClaudeInstance(entry) || entry?.enabled === false) continue;
    let sessionRoot = null;
    for (const dir of candidateDirs(entry)) {
      sessionRoot = resolveSessionRoot(dir);
      if (sessionRoot) break;
    }
    sessionRoot ??= defaultSessionRoot();
    if (!sessionRoot) continue;
    instances.set(instanceId, { instanceId, sessionRoot });
  }
  return [...instances.values()];
}

/**
 * 聚合默认目录与全部实例目录，按规范化真实路径去重。
 * `stateRoot` 为显式来源时同样只聚合该状态的实例配置，不越界探测其他 T3 状态。
 */
export function aggregateNativeRoots(stateRoot, instances = discoverClaudeInstances(stateRoot)) {
  const roots = [];
  const seen = new Set();
  const add = (dir) => {
    if (!dir) return;
    const canonical = canonicalPath(dir);
    if (seen.has(canonical)) return;
    seen.add(canonical);
    roots.push(canonical);
  };
  add(defaultSessionRoot());
  for (const instance of instances) add(instance.sessionRoot);
  return roots;
}
