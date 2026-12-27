import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import * as zlib from "node:zlib";
import { bufferToLines, readJsonlLines } from "../../jsonl-reader.mjs";
import { readStableValue } from "../../stable-read.mjs";
import { expandPath } from "../lib/paths.mjs";
import { filesVersionToken } from "../lib/protocol.mjs";

/** zstd 解压缩子进程标准输出上限 (512MB)，用于兼容单条超大会话日志 */
export const ZSTD_OUTPUT_BUFFER_BYTES = 512 * 1024 * 1024;

/**
 * 读取 rollout 会话日志文件内容；
 * 若文件为 `.zst` 压缩包，则调用系统 `zstd -dc` 解压为 UTF-8 字符串；
 * 否则直接读取 UTF-8 文本。
 * @param {string} filePath - 文件绝对路径
 * @returns {string} 日志文本
 */
export function readRolloutFile(filePath) {
  if (filePath.endsWith(".zst")) {
    if (typeof zlib.zstdDecompressSync === "function") {
      return zlib.zstdDecompressSync(readFileSync(filePath)).toString("utf8");
    }
    const envPath = process.env.PATH || "";
    const parts = envPath ? envPath.split(path.delimiter) : [];
    const extraPaths = process.platform === "win32"
      ? []
      : ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    const combinedPath = [...new Set([...parts, ...extraPaths])].join(path.delimiter);
    const res = spawnSync("zstd", ["-dc", filePath], {
      env: { ...process.env, PATH: combinedPath },
      maxBuffer: ZSTD_OUTPUT_BUFFER_BYTES,
      timeout: 30_000,
      encoding: "utf8",
    });
    if (res.error) throw res.error;
    if (res.status !== 0) {
      throw new Error(`zstd exited with code ${res.status}: ${(res.stderr || "").trim()}`);
    }
    return res.stdout;
  }
  return readFileSync(filePath, "utf8");
}

/**
 * 递归向上探测并获取 Codex 的用户主配置/数据目录 (如 `~/.codex`)
 * @param {string} rolloutPath - 某 rollout 文件的绝对路径
 * @param {string|null} [sourceLocation=null] - 显式传入的数据源位置
 * @returns {string|null} Codex 根目录绝对路径或 null
 */
export function findCodexRoot(rolloutPath, sourceLocation = null) {
  let current = path.dirname(rolloutPath);
  while (current && current !== path.dirname(current)) {
    const base = path.basename(current);
    if (base === "sessions" || base === "archived_sessions") {
      return path.dirname(current);
    }
    if (base === ".codex") {
      return current;
    }
    current = path.dirname(current);
  }
  const expandedLocation = expandPath(sourceLocation);
  if (expandedLocation && existsSync(expandedLocation)) {
    try {
      if (statSync(expandedLocation).isDirectory()) return expandedLocation;
      return path.dirname(expandedLocation);
    } catch {}
  }
  return null;
}

/**
 * 针对数据库中的原始 rollout_path，解析定位磁盘上实际存在的文件路径。
 * 兼容未压缩的 `.jsonl`、被 zstd 压缩后的 `.jsonl.zst` 以及归档至 `archived_sessions` 目录下的情况。
 * @param {string|null} rawPath - 原始日志路径
 * @param {string|null} [sourceLocation=null] - 显式传入的数据源位置
 * @returns {string|null} 存在的真实文件绝对路径，若均不存在则返回 null
 */
export function resolveRolloutPath(rawPath, sourceLocation = null) {
  if (!rawPath) return null;
  const expanded = expandPath(rawPath);
  if (!expanded) return null;
  if (existsSync(expanded)) return expanded;
  if (existsSync(`${expanded}.zst`)) return `${expanded}.zst`;
  const baseName = path.basename(expanded);
  const codexRoot = findCodexRoot(expanded, sourceLocation);
  if (codexRoot) {
    const archPath = path.join(codexRoot, "archived_sessions", baseName);
    if (existsSync(archPath)) return archPath;
    if (existsSync(`${archPath}.zst`)) return `${archPath}.zst`;
  }
  return null;
}

/**
 * 合并一个会话的所有分卷（Paginated Rollouts）日志内容；
 * 针对各分卷的首行 history_base.end_ordinal_exclusive 进行对齐去重，无缝拼接事件流。
 * @param {Array<string>} filePaths - 按时间顺序排列的分卷绝对路径列表
 * @returns {string} 拼接去重后的完整 JSONL 文本
 */
export function readRolloutLines(filePath) {
  if (filePath.endsWith(".zst")) {
    if (typeof zlib.zstdDecompressSync === "function") {
      return bufferToLines(zlib.zstdDecompressSync(readFileSync(filePath)));
    }
    const envPath = process.env.PATH || "";
    const parts = envPath ? envPath.split(path.delimiter) : [];
    const extraPaths = process.platform === "win32"
      ? []
      : ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    const combinedPath = [...new Set([...parts, ...extraPaths])].join(path.delimiter);
    const res = spawnSync("zstd", ["-dc", filePath], {
      env: { ...process.env, PATH: combinedPath },
      maxBuffer: ZSTD_OUTPUT_BUFFER_BYTES,
      timeout: 30_000,
      encoding: null,
    });
    if (res.error) throw res.error;
    if (res.status !== 0) {
      throw new Error(`zstd exited with code ${res.status}: ${(res.stderr || Buffer.alloc(0)).toString("utf8").trim()}`);
    }
    return bufferToLines(res.stdout);
  }
  return readJsonlLines(filePath);
}

export function mergeRolloutLines(filePaths) {
  if (filePaths.length === 0) return [];
  if (filePaths.length === 1) return readRolloutLines(filePaths[0]).filter((l) => l.trim());

  let accumulatedLines = [];
  for (let i = 0; i < filePaths.length; i++) {
    const lines = readRolloutLines(filePaths[i]).filter((l) => l.trim());
    if (lines.length === 0) continue;

    let historyBaseEndOrd = null;
    try {
      const first = JSON.parse(lines[0]);
      const hb = first.payload?.history_base ?? first.history_base;
      if (hb && Number.isInteger(hb.end_ordinal_exclusive)) {
        historyBaseEndOrd = hb.end_ordinal_exclusive;
      }
    } catch {}

    if (historyBaseEndOrd != null) {
      accumulatedLines = accumulatedLines.filter((line) => {
        try {
          const parsed = JSON.parse(line);
          const ord = parsed.ordinal ?? parsed.payload?.ordinal;
          return ord == null || ord < historyBaseEndOrd;
        } catch {
          return true;
        }
      });
    } else {
      let startOrd = null;
      try {
        const first = JSON.parse(lines[0]);
        startOrd = first.ordinal ?? first.payload?.ordinal;
      } catch {}

      if (startOrd === 0 && accumulatedLines.length > 0) {
        accumulatedLines = [];
      }
    }

    accumulatedLines.push(...lines);
  }

  return accumulatedLines;
}

export function mergeRolloutFiles(filePaths) {
  if (filePaths.length === 0) return "";
  if (filePaths.length === 1) return readRolloutFile(filePaths[0]);
  return mergeRolloutLines(filePaths).join("\n");
}

export function readStableRolloutLines(filePaths, updatedAt = null) {
  const res = readStableValue({
    readToken: () => filesVersionToken(filePaths, updatedAt),
    readValue: () => mergeRolloutLines(filePaths),
    label: filePaths.join(", "),
  });
  return { lines: res.value, versionToken: res.versionToken };
}

/**
 * 具有并发变更校验的安全文件读取函数；
 * 在读取前后对比文件 Token，若读取期间文件被 Codex 追加写入，则自动重试一次或抛出异常。
 * @param {Array<string>} filePaths - 文件路径列表
 * @param {string|null} [updatedAt=null] - 更新时间
 * @returns {{ text: string, versionToken: string }} 稳定内容与校验 Token
 */
export function readStableRollout(filePaths, updatedAt = null) {
  const res = readStableValue({
    readToken: () => filesVersionToken(filePaths, updatedAt),
    readValue: () => mergeRolloutFiles(filePaths),
    label: filePaths.join(", "),
  });
  return { text: res.value, versionToken: res.versionToken };
}

export function readStableFile(filePath, updatedAt = null) {
  return readStableRollout([filePath], updatedAt);
}

let _sessionFilesCacheKey = null;
let _sessionFilesCache = null;

export function findSessionsRoot(rolloutPath) {
  let current = path.dirname(rolloutPath);
  while (current && current !== path.dirname(current)) {
    if (path.basename(current) === "sessions") {
      return current;
    }
    current = path.dirname(current);
  }
  return path.dirname(rolloutPath);
}

export function getSessionFilesMap(sessionsDir, sourceLocation = null) {
  const cacheKey = `${sessionsDir}\0${sourceLocation ?? ""}`;
  if (_sessionFilesCache && _sessionFilesCacheKey === cacheKey) {
    return _sessionFilesCache;
  }
  const map = new Map();
  function walk(dir, depth = 0) {
    if (depth > 4 || !existsSync(dir)) return;
    try {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          walk(fullPath, depth + 1);
        } else if (
          entry.isFile() &&
          (entry.name.endsWith(".jsonl") || entry.name.endsWith(".jsonl.zst")) &&
          entry.name.startsWith("rollout-")
        ) {
          const match = entry.name.match(
            /^rollout-.*-([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})(?:_[^.]+)?\.jsonl(?:\.zst)?$/,
          );
          if (match) {
            const sId = match[1];
            if (!map.has(sId)) map.set(sId, []);
            map.get(sId).push(fullPath);
          }
        }
      }
    } catch {}
  }
  walk(sessionsDir);
  const codexRoot = findCodexRoot(sessionsDir, sourceLocation);
  if (codexRoot) {
    const archDir = path.join(codexRoot, "archived_sessions");
    if (existsSync(archDir) && archDir !== sessionsDir) {
      walk(archDir, 0);
    }
  }
  for (const [, files] of map.entries()) {
    files.sort((a, b) => path.basename(a).localeCompare(path.basename(b)));
  }
  _sessionFilesCacheKey = cacheKey;
  _sessionFilesCache = map;
  return map;
}

export function rolloutFilesForSession(rolloutPath, sessionId, sourceLocation = null) {
  const expanded = resolveRolloutPath(rolloutPath, sourceLocation);
  if (!expanded || !existsSync(expanded)) return [];
  if (sessionId) {
    const parentDir = path.dirname(expanded);
    try {
      if (existsSync(parentDir)) {
        const localMatches = [];
        for (const entry of readdirSync(parentDir, { withFileTypes: true })) {
          if (
            entry.isFile() &&
            entry.name.startsWith("rollout-") &&
            entry.name.includes(sessionId) &&
            (entry.name.endsWith(".jsonl") || entry.name.endsWith(".jsonl.zst"))
          ) {
            localMatches.push(path.join(parentDir, entry.name));
          }
        }
        if (localMatches.length > 0) {
          localMatches.sort((a, b) => path.basename(a).localeCompare(path.basename(b)));
          return localMatches;
        }
      }
    } catch {}

    const sessionsRoot = findSessionsRoot(expanded);
    if (sessionsRoot) {
      const map = getSessionFilesMap(sessionsRoot, sourceLocation);
      const files = map.get(sessionId);
      if (files && files.length > 0) {
        return files;
      }
    }
  }
  return [expanded];
}
