/**
 * @file 子代理文件发现、元数据索引与父会话 ID 解析
 */
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { forEachFileLine } from "../../jsonl-reader.mjs";
import { stringField } from "../lib/json.mjs";

/**
 * 列出某个父会话文件对应的子代理文件。
 *
 * 兼容两种宿主布局：`<sessionId>/subagents/agent-*.jsonl`（现行）与
 * `<同目录>/subagents/*.jsonl`（早期版本与测试夹具）。
 * @param {string} parentFilePath
 * @returns {string[]}
 */
export function discoverSubagentFiles(parentFilePath) {
  if (!parentFilePath) return [];
  const sessionId = path.basename(parentFilePath, ".jsonl");
  const dir = path.dirname(parentFilePath);
  const candidates = [
    path.join(dir, sessionId, "subagents"),
    path.join(dir, "subagents"),
  ];
  const files = new Set();
  for (const subagentsDir of candidates) {
    if (!existsSync(subagentsDir)) continue;
    try {
      for (const entry of readdirSync(subagentsDir, { withFileTypes: true })) {
        if (!entry.isFile() || !entry.name.endsWith(".jsonl")) continue;
        files.add(path.join(subagentsDir, entry.name));
      }
    } catch {}
  }
  return [...files];
}

export function agentIdFromFilePath(agentFile) {
  const stem = path.basename(agentFile, ".jsonl");
  return stem.startsWith("agent-") ? stem.slice("agent-".length) : stem;
}

export function readSubagentMeta(agentFile) {
  const metaPath = agentFile.replace(/\.jsonl$/, ".meta.json");
  if (!existsSync(metaPath)) return null;
  try {
    return JSON.parse(readFileSync(metaPath, "utf8"));
  } catch {
    return null;
  }
}

export function subagentMetaIndex(agentFiles) {
  const map = new Map();
  for (const file of agentFiles) {
    const meta = readSubagentMeta(file);
    if (meta?.toolUseId) map.set(meta.toolUseId, { ...meta, agentId: agentIdFromFilePath(file) });
  }
  return map;
}

/**
 * 解析子代理文件所属的父会话 external_id。
 *
 * 子代理文件内部每一行的 `sessionId` 与父会话相同（这是宿主既有事实），
 * 因此优先取行内 `sessionId`；取不到时退回目录名推断。
 * @param {string} agentFile
 * @returns {string}
 */
export function resolveParentExternalIdForSubagent(agentFile) {
  let foundSessionId = null;
  try {
    forEachFileLine(agentFile, (line) => {
      if (!line.trim()) return;
      let value;
      try {
        value = JSON.parse(line);
      } catch {
        return;
      }
      const sessionId = stringField(value, ["sessionId", "session_id"]);
      if (sessionId) {
        foundSessionId = sessionId;
        return false;
      }
    }, { chunkBytes: 16 * 1024 });
  } catch {}
  if (foundSessionId) return foundSessionId;
  const subagentsDir = path.dirname(agentFile);
  if (path.basename(subagentsDir) === "subagents") {
    const parentDir = path.dirname(subagentsDir);
    const candidate = path.basename(parentDir);
    if (candidate && existsSync(path.join(path.dirname(parentDir), `${candidate}.jsonl`))) {
      return candidate;
    }
  }
  return path.basename(agentFile, ".jsonl");
}
