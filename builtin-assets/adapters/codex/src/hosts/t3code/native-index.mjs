import { existsSync, realpathSync } from "node:fs";
import { buildThreadHierarchy, resolveStateDbPath, sessionRows } from "../codex/sqlite-threads.mjs";

function realpathOrResolve(value) {
  try {
    return realpathSync(value);
  } catch {
    return value;
  }
}

/**
 * 按 `state_5.sqlite` 真实路径去重原生目录。影子目录常以软链共享同一 state 库，
 * 若不规范化真实路径，同一份会话会被扫描两遍。
 */
export function dedupeNativeRoots(roots) {
  const seen = new Set();
  const out = [];
  for (const sourceLocation of roots) {
    const dbPath = resolveStateDbPath(sourceLocation);
    if (!dbPath || !existsSync(dbPath)) continue;
    const key = realpathOrResolve(dbPath);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(sourceLocation);
  }
  return out;
}

/**
 * 建立「原生会话 ID -> 线程行 / 所属目录 / 父子树」索引。
 * 索引同时包含子代理行，供 T3 宿主缝合时定位底层 rollout。
 */
export function buildNativeIndex(roots) {
  const entries = new Map();
  const rootData = [];
  for (const sourceLocation of dedupeNativeRoots(roots)) {
    const dbPath = resolveStateDbPath(sourceLocation);
    if (!dbPath) continue;
    const rows = sessionRows({ sourceLocation, includeTitle: true, includeSubagents: true });
    const hierarchy = rows.length
      ? buildThreadHierarchy(rows, dbPath)
      : { rowById: new Map(), parentByChild: new Map(), childrenByParent: new Map() };
    rootData.push({ sourceLocation, dbPath, rows, hierarchy });
    for (const row of rows) {
      const id = String(row.id);
      if (!entries.has(id)) entries.set(id, { row, sourceLocation, dbPath, hierarchy });
    }
  }
  return { entries, roots: rootData };
}

/** 递归收集某个原生会话下的全部子代理行。 */
export function collectDescendantRows(rootId, hierarchy) {
  const out = [];
  const seen = new Set([String(rootId)]);
  const walk = (currentId) => {
    for (const childRow of hierarchy.childrenByParent.get(currentId) ?? []) {
      const childId = String(childRow.id);
      if (seen.has(childId)) continue;
      seen.add(childId);
      out.push(childRow);
      walk(childId);
    }
  };
  walk(String(rootId));
  return out;
}

/** 把认领集合扩展到被认领会话的原生子代理，避免同一子代理在原生与 T3 两侧重复。 */
export function expandClaimedWithSubagents(claimed, index) {
  if (claimed.size === 0) return claimed;
  const expanded = new Set(claimed);
  const queue = [...claimed];
  while (queue.length > 0) {
    const id = String(queue.pop());
    const entry = index.entries.get(id);
    if (!entry) continue;
    for (const childRow of entry.hierarchy.childrenByParent.get(id) ?? []) {
      const childId = String(childRow.id);
      if (expanded.has(childId)) continue;
      expanded.add(childId);
      queue.push(childId);
    }
  }
  return expanded;
}
