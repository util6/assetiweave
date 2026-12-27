import { isInternalExecutionPath } from "../../lib/paths.mjs";
import {
  allSessionRows,
  childRowsForParents,
  sessionQueryContext,
  sessionRowsById,
} from "../opencode/sqlite-sessions.mjs";

export function createNativeLocator(dataDbs) {
  const contexts = new Map();
  const locateCache = new Map();
  const childrenCache = new Map();
  let preloaded = false;

  function contextFor(dbPath) {
    if (!contexts.has(dbPath)) {
      let context = null;
      try {
        context = sessionQueryContext(dbPath);
      } catch {
        context = null;
      }
      contexts.set(dbPath, context);
    }
    return contexts.get(dbPath);
  }

  function preloadAll() {
    if (preloaded) return;
    preloaded = true;
    for (const dbPath of dataDbs) {
      const context = contextFor(dbPath);
      if (!context) continue;
      let rows = [];
      try {
        rows = allSessionRows(context, dbPath);
      } catch {
        continue;
      }
      const childBuckets = new Map();
      for (const row of rows) {
        const id = String(row.id);
        if (!locateCache.has(id)) {
          locateCache.set(id, { dbPath, context, row });
        }
        if (row.parent_id != null && row.parent_id !== "" && !isInternalExecutionPath(row.project_path)) {
          const parentKey = `${dbPath}\u0000${String(row.parent_id)}`;
          const list = childBuckets.get(parentKey) ?? [];
          list.push(row);
          childBuckets.set(parentKey, list);
        }
      }
      for (const [parentKey, list] of childBuckets) {
        childrenCache.set(parentKey, list.reverse());
      }
    }
  }

  function locate(nativeSessionId) {
    if (!nativeSessionId) return null;
    const key = String(nativeSessionId);
    if (locateCache.has(key)) return locateCache.get(key);
    if (preloaded) return null;
    for (const dbPath of dataDbs) {
      const context = contextFor(dbPath);
      if (!context) continue;
      try {
        const rows = sessionRowsById(context, dbPath, key);
        if (rows.length > 0) {
          const hit = { dbPath, context, row: rows[0] };
          locateCache.set(key, hit);
          return hit;
        }
      } catch {}
    }
    locateCache.set(key, null);
    return null;
  }

  function childrenOf(nativeSessionId) {
    const located = locate(nativeSessionId);
    if (!located?.context) return [];
    const parentKey = `${located.dbPath}\u0000${String(nativeSessionId)}`;
    if (childrenCache.has(parentKey)) return childrenCache.get(parentKey);
    if (preloaded) return [];
    try {
      const rows = childRowsForParents(located.context, located.dbPath, [String(nativeSessionId)])
        .filter((row) => !isInternalExecutionPath(row.project_path));
      childrenCache.set(parentKey, rows);
      return rows;
    } catch {
      return [];
    }
  }

  function locateFresh(nativeSessionId) {
    if (!nativeSessionId) return null;
    const key = String(nativeSessionId);
    const cached = locateCache.get(key);
    const orderedDbs = cached?.dbPath
      ? [cached.dbPath, ...dataDbs.filter((dbPath) => dbPath !== cached.dbPath)]
      : dataDbs;
    for (const dbPath of orderedDbs) {
      const context = contextFor(dbPath);
      if (!context) continue;
      try {
        const rows = sessionRowsById(context, dbPath, key);
        if (rows.length > 0) {
          const hit = { dbPath, context, row: rows[0] };
          locateCache.set(key, hit);
          return hit;
        }
      } catch {}
    }
    locateCache.set(key, null);
    return null;
  }

  function childrenOfFresh(nativeSessionId, locatedOverride = null) {
    const located = locatedOverride ?? locateFresh(nativeSessionId);
    if (!located?.context) return [];
    const parentKey = `${located.dbPath}\u0000${String(nativeSessionId)}`;
    try {
      const rows = childRowsForParents(located.context, located.dbPath, [String(nativeSessionId)])
        .filter((row) => !isInternalExecutionPath(row.project_path));
      childrenCache.set(parentKey, rows);
      return rows;
    } catch {
      return [];
    }
  }

  return { locate, locateFresh, childrenOf, childrenOfFresh, contextFor, preloadAll };
}
