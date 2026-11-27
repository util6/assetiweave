/**
 * @file 跨多账号目录定位底层 Claude Code 原生会话文件与子代理文件。
 */
import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { isSubagentSessionPath } from "../../lib/paths.mjs";
import { discoverSubagentFiles } from "../../raw/subagent-files.mjs";
import { normalizeNativeSessionId } from "./ids.mjs";

export function statOrNull(filePath) {
  try {
    const stat = statSync(filePath);
    return stat.isFile() ? stat : null;
  } catch {
    return null;
  }
}

function listJsonlFiles(root) {
  if (!root || !existsSync(root)) return [];
  const files = [];
  const stack = [root];
  while (stack.length) {
    const dir = stack.pop();
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const fullPath = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(fullPath);
      } else if (entry.isFile() && entry.name.endsWith(".jsonl")) {
        files.push(fullPath);
      }
    }
  }
  return files;
}

/**
 * 建立「原生会话标识 -> JSONL 文件」索引。仅索引父会话文件，子代理文件按其父会话折叠。
 * `instanceId` 命中时优先在该账号目录内定位，未命中再全目录回退。
 */
export function createNativeLocator(roots, instances = []) {
  const rootIndexes = new Map();

  function indexRoot(root) {
    if (rootIndexes.has(root)) return rootIndexes.get(root);
    const index = new Map();
    for (const filePath of listJsonlFiles(root)) {
      if (isSubagentSessionPath(filePath)) continue;
      const sessionId = normalizeNativeSessionId(path.basename(filePath, ".jsonl"));
      if (!sessionId) continue;
      if (!index.has(sessionId)) index.set(sessionId, filePath);
    }
    rootIndexes.set(root, index);
    return index;
  }

  function locate(nativeSessionId, instanceId = null) {
    const key = normalizeNativeSessionId(nativeSessionId);
    if (!key) return null;
    if (instanceId) {
      const instance = instances.find((candidate) => candidate.instanceId === instanceId);
      if (instance) {
        const hit = indexRoot(instance.sessionRoot).get(key);
        if (hit) return { filePath: hit, instance };
      }
    }
    for (const root of roots) {
      const hit = indexRoot(root).get(key);
      if (hit) {
        return {
          filePath: hit,
          instance: instances.find((candidate) => candidate.sessionRoot === root) ?? null,
        };
      }
    }
    return null;
  }

  return { locate, roots, instances };
}

/** 递归收集各段原生会话名下的子代理文件（含尺寸与修改时间，供增量指纹使用）。 */
export function collectSubagentFiles(resolvedSegments) {
  const seen = new Set();
  const files = [];
  const walk = (parentFilePath) => {
    for (const childFile of discoverSubagentFiles(parentFilePath)) {
      if (seen.has(childFile)) continue;
      const stat = statOrNull(childFile);
      if (!stat) continue;
      seen.add(childFile);
      files.push({
        childId: path.basename(childFile, ".jsonl").replace(/^agent-/, ""),
        filePath: childFile,
        size: stat.size,
        mtimeMs: stat.mtimeMs,
      });
      walk(childFile);
    }
  };
  for (const segment of resolvedSegments) {
    if (segment.located?.filePath) walk(segment.located.filePath);
  }
  return files;
}
