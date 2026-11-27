import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";

const NOISE_DIR_SEGMENTS = new Set([
  "traces",
  "tasks",
  "sessions",
  "logs",
  "file-history",
  "shell-snapshots",
  "subagents",
  "subagent",
]);

const UUID_FILE_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function readJsonFile(filePath) {
  try {
    return JSON.parse(readFileSync(filePath, "utf8"));
  } catch {
    return null;
  }
}

function listDirs(dirPath) {
  try {
    return readdirSync(dirPath, { withFileTypes: true })
      .filter((entry) => entry.isDirectory())
      .map((entry) => entry.name);
  } catch {
    return [];
  }
}

function readSettings(stateRoot) {
  return readJsonFile(path.join(stateRoot, "settings.json"));
}

function isAcpInstance(entry) {
  const driver = String(entry?.driver ?? "").toLowerCase();
  // 其他驱动（codex / opencode / antigravity / claude）绝不归本适配器接管。
  if (driver && driver !== "acpregistry") return false;
  const commandPath = String(entry?.config?.commandPath ?? "");
  const args = Array.isArray(entry?.config?.commandArgs) ? entry.config.commandArgs : [];
  const hay = [commandPath, ...args, entry?.displayName].filter(Boolean).join(" ").toLowerCase();
  // 通用 ACP 注册只说明走 ACP，仍需 Cockpit 挂载入口或 WorkBuddy/CodeBuddy 平台线索。
  if (hay.includes("/providers/cockpit/")) return true;
  return /workbuddy|codebuddy/.test(hay);
}

function resolveInstanceDir(stateRoot, entry, fallbackId) {
  const args = Array.isArray(entry?.config?.commandArgs) ? entry.config.commandArgs : [];
  for (const arg of args) {
    if (typeof arg !== "string") continue;
    const markerIndex = arg.indexOf("/providers/cockpit/");
    if (markerIndex >= 0) return path.dirname(arg);
  }
  const cockpitRoot = path.join(stateRoot, "providers", "cockpit");
  if (!existsSync(cockpitRoot)) return null;
  for (const driverKey of listDirs(cockpitRoot)) {
    const candidate = path.join(cockpitRoot, driverKey, fallbackId);
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

function classifyPlatform({ binding, instanceDir, entry, instanceId }) {
  const bindingPlatform = String(
    binding?.platform ?? binding?.providerPlatform ?? binding?.client ?? "",
  ).trim().toLowerCase();
  if (bindingPlatform === "workbuddy" || bindingPlatform === "codebuddy") return bindingPlatform;

  const hay = [
    bindingPlatform,
    binding?.displayName,
    instanceId,
    instanceDir,
    entry?.displayName,
    entry?.config?.commandPath,
  ].filter(Boolean).join(" ").toLowerCase();
  if (hay.includes("workbuddy")) return "workbuddy";
  if (hay.includes("codebuddy")) return "codebuddy";
  return null;
}

function resolveProfileDir(instanceDir) {
  const defaultProfile = path.join(instanceDir, "profile");
  if (existsSync(defaultProfile)) return defaultProfile;
  try {
    const launch = readFileSync(path.join(instanceDir, "launch.cjs"), "utf8");
    const match = launch.match(/(?:WORKBUDDY|CODEBUDDY)_CONFIG_DIR\s*=\s*[^"'\n]*["']([^"']+)["']/);
    if (match?.[1]) {
      const value = match[1].trim();
      const resolved = path.isAbsolute(value) ? value : path.resolve(instanceDir, value);
      if (existsSync(resolved)) return resolved;
    }
  } catch {}
  return existsSync(defaultProfile) ? defaultProfile : null;
}

function registerInstance(instances, { instanceId, instanceDir, entry = null, driverKey = null }) {
  if (!instanceId || !instanceDir || !existsSync(instanceDir)) return;
  if (instances.has(instanceId)) return;
  const binding = readJsonFile(path.join(instanceDir, "binding-meta.json"));
  const platform = classifyPlatform({ binding, instanceDir, entry, instanceId: `${instanceId} ${driverKey ?? ""}` });
  if (!platform) return;
  const profileDir = resolveProfileDir(instanceDir);
  if (!profileDir) return;
  instances.set(instanceId, { instanceId, platform, instanceDir, profileDir });
}

/**
 * 读取 T3 状态目录下的实例配置，聚合所有以通用 ACP 注册方式挂载的 WorkBuddy / CodeBuddy 实例。
 * 两级判据：settings.json 的启动入口路径 + binding-meta.json 的平台标记；缺失配置时回退目录约定扫描。
 */
export function discoverInstances(stateRoot) {
  if (!stateRoot) return [];
  const instances = new Map();

  const settings = readSettings(stateRoot);
  for (const [instanceId, entry] of Object.entries(settings?.providerInstances ?? {})) {
    if (!isAcpInstance(entry)) continue;
    const instanceDir = resolveInstanceDir(stateRoot, entry, instanceId);
    if (!instanceDir) continue;
    registerInstance(instances, { instanceId, instanceDir, entry });
  }

  const cockpitRoot = path.join(stateRoot, "providers", "cockpit");
  if (existsSync(cockpitRoot)) {
    for (const driverKey of listDirs(cockpitRoot)) {
      for (const instanceId of listDirs(path.join(cockpitRoot, driverKey))) {
        registerInstance(instances, {
          instanceId,
          instanceDir: path.join(cockpitRoot, driverKey, instanceId),
          driverKey,
        });
      }
    }
  }

  return Array.from(instances.values()).sort((a, b) => a.instanceId.localeCompare(b.instanceId));
}

function hasNoiseSegment(filePath) {
  return filePath.split(path.sep).some((segment) => NOISE_DIR_SEGMENTS.has(segment.toLowerCase()));
}

/**
 * 在隔离配置目录的 `projects/**` 下建立"原生会话 UUID -> JSONL 文件"索引。
 * 显式跳过 traces/tasks/sessions/subagents 等噪音目录与运行期临时文件。
 */
export function createNativeSessionLocator(instances) {
  const profileIndexes = new Map();

  function indexProfile(profileDir) {
    if (profileIndexes.has(profileDir)) return profileIndexes.get(profileDir);
    const index = new Map();
    const projectsDir = path.join(profileDir, "projects");
    if (existsSync(projectsDir)) {
      for (const projectSlug of listDirs(projectsDir)) {
        const projectDir = path.join(projectsDir, projectSlug);
        let entries = [];
        try {
          entries = readdirSync(projectDir, { withFileTypes: true });
        } catch {
          continue;
        }
        for (const entry of entries) {
          if (!entry.isFile() || !entry.name.endsWith(".jsonl") || entry.name.endsWith(".ndjson")) continue;
          const sessionId = entry.name.slice(0, -".jsonl".length);
          if (!UUID_FILE_RE.test(sessionId)) continue;
          const filePath = path.join(projectDir, entry.name);
          if (hasNoiseSegment(filePath)) continue;
          const normalized = sessionId.toLowerCase();
          if (!index.has(normalized)) index.set(normalized, filePath);
        }
      }
    }
    profileIndexes.set(profileDir, index);
    return index;
  }

  function locate(nativeSessionId, instanceId = null) {
    const normalized = String(nativeSessionId ?? "").toLowerCase();
    if (!normalized) return null;
    if (instanceId) {
      const direct = instances.find((inst) => inst.instanceId === instanceId);
      if (direct) {
        const hit = indexProfile(direct.profileDir).get(normalized);
        if (hit) return { filePath: hit, instance: direct };
      }
    }
    for (const inst of instances) {
      const hit = indexProfile(inst.profileDir).get(normalized);
      if (hit) return { filePath: hit, instance: inst };
    }
    return null;
  }

  function flavorOf(located) {
    if (!located) return null;
    if (located.instance?.platform) return located.instance.platform;
    const normalized = located.filePath.toLowerCase();
    if (normalized.includes("workbuddy")) return "workbuddy";
    if (normalized.includes("codebuddy")) return "codebuddy";
    return null;
  }

  return { locate, flavorOf, instances };
}

export function statOrNull(filePath) {
  try {
    const stat = statSync(filePath);
    return stat.isFile() ? stat : null;
  } catch {
    return null;
  }
}
