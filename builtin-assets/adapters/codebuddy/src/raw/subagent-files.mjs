import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { readFirstFileLines } from "../../jsonl-reader.mjs";

export function findSubagentsForSession(filePath, sessionId) {
  if (!filePath || !sessionId) return [];
  const subagentsDir = path.join(path.dirname(filePath), sessionId, "subagents");
  if (!existsSync(subagentsDir)) return [];
  const list = [];
  try {
    for (const entry of readdirSync(subagentsDir, { withFileTypes: true })) {
      if (entry.isFile() && entry.name.endsWith(".jsonl")) {
        const subPath = path.join(subagentsDir, entry.name);
        const id = path.basename(entry.name, ".jsonl");
        let promptSnippet = "";
        let childSessionId = null;
        try {
          const lines = readFirstFileLines(subPath, 8);
          const first = lines[0] ? JSON.parse(lines[0]) : null;
          promptSnippet = first?.content?.[0]?.text || "";
          // 子文件通常自带独立 sessionId，直接作为子会话 external_id；
          // 头部若干行里取第一个非空值即可，不必全量扫描。
          for (const raw of lines) {
            if (!raw?.trim()) continue;
            try {
              const value = JSON.parse(raw);
              if (typeof value?.sessionId === "string" && value.sessionId.trim()) {
                childSessionId = value.sessionId.trim();
                break;
              }
            } catch {}
          }
        } catch {}
        list.push({ id, path: subPath, prompt: promptSnippet, sessionId: childSessionId });
      }
    }
  } catch {}
  return list;
}

/** 读取子代理文件前若干行里的原生 sessionId；缺失时返回 null。 */
export function readInternalSessionId(filePath) {
  try {
    for (const raw of readFirstFileLines(filePath, 8)) {
      if (!raw?.trim()) continue;
      try {
        const value = JSON.parse(raw);
        if (typeof value?.sessionId === "string" && value.sessionId.trim()) return value.sessionId.trim();
      } catch {}
    }
  } catch {}
  return null;
}
