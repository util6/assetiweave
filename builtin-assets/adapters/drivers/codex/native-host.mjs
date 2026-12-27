/**
 * @file Native Codex session discovery, claimed-ID subagent expansion, and multi-root deduplication.
 */
import { rowIsSubagent } from "./subagents.mjs";
import {
  buildSessionForest,
  collectDescendantSessions,
  topAncestorId,
} from "./session-forest.mjs";
import {
  buildThreadHierarchy,
  listSessions as listRootSessions,
  resolveStateDbPath,
  sessionRows,
} from "./sqlite-threads.mjs";

export function expandClaimedWithSubagents(claimed, hierarchy) {
  if (!claimed || claimed.size === 0) return new Set();
  const expanded = new Set(claimed);
  const queue = [...claimed];
  while (queue.length > 0) {
    const id = String(queue.pop());
    for (const childRow of hierarchy.childrenByParent.get(id) ?? []) {
      const childId = String(childRow.id);
      if (expanded.has(childId)) continue;
      expanded.add(childId);
      queue.push(childId);
    }
  }
  return expanded;
}

function readSingleRootSessions(host, sourceLocation, sessionId, claimedNativeIds) {
  const dbPath = resolveStateDbPath(host, sourceLocation);
  if (!dbPath) return [];
  const allRows = sessionRows(host, {
    sourceLocation,
    includeTitle: true,
    includeSubagents: true,
  });
  if (!allRows.length) return [];
  const hierarchy = buildThreadHierarchy(host, allRows, dbPath);
  const expandedClaimed = expandClaimedWithSubagents(claimedNativeIds, hierarchy);
  const rows = expandedClaimed.size > 0
    ? allRows.filter((row) => !expandedClaimed.has(String(row.id)))
    : allRows;
  if (!rows.length) return [];

  const filteredHierarchy = expandedClaimed.size > 0
    ? buildThreadHierarchy(host, rows, dbPath)
    : hierarchy;
  const rootRows = rows.filter((row) => !rowIsSubagent(row));
  const orphanSubagents = rows.filter((row) => rowIsSubagent(row));

  if (sessionId == null) {
    const sessionsById = buildSessionForest(host, {
      roots: rootRows,
      hierarchy: filteredHierarchy,
      sourceLocation,
    });
    const ordered = [];
    const seen = new Set();
    const pushSession = (session) => {
      if (!session || seen.has(session.external_id)) return;
      seen.add(session.external_id);
      ordered.push(session);
    };
    for (const root of rootRows) {
      const session = sessionsById.get(String(root.id));
      if (!session) continue;
      pushSession(session);
      for (const descendant of collectDescendantSessions(String(root.id), filteredHierarchy, sessionsById)) {
        pushSession(descendant);
      }
    }
    for (const orphan of orphanSubagents) {
      if (sessionsById.has(String(orphan.id))) continue;
      const standalone = buildSessionForest(host, {
        roots: [orphan],
        hierarchy: filteredHierarchy,
        sourceLocation,
      }).get(String(orphan.id));
      if (standalone) pushSession(standalone);
    }
    return ordered;
  }

  const requestedRow = filteredHierarchy.rowById.get(String(sessionId));
  if (!requestedRow) return [];

  const topId = topAncestorId(String(requestedRow.id), filteredHierarchy);
  const topRow = filteredHierarchy.rowById.get(topId);
  const effectiveSessions = buildSessionForest(host, {
    roots: topRow ? [topRow] : [requestedRow],
    hierarchy: filteredHierarchy,
    sourceLocation,
  });
  const targetSession = effectiveSessions.get(String(requestedRow.id));
  if (!targetSession) return [];

  if (rowIsSubagent(requestedRow)) {
    return [targetSession];
  }
  return [
    targetSession,
    ...collectDescendantSessions(String(requestedRow.id), filteredHierarchy, effectiveSessions),
  ].filter(Boolean);
}

export function listNativeSessions(host, roots, skipNativeIds = null) {
  const descriptors = [];
  const seen = new Set();
  for (const root of roots) {
    const dbPath = resolveStateDbPath(host, root);
    if (!dbPath) continue;
    let expandedClaimed = skipNativeIds;
    if (skipNativeIds && skipNativeIds.size > 0) {
      const allRows = sessionRows(host, { sourceLocation: root, includeTitle: false, includeSubagents: true });
      const hierarchy = buildThreadHierarchy(host, allRows, dbPath);
      expandedClaimed = expandClaimedWithSubagents(skipNativeIds, hierarchy);
    }
    for (const desc of listRootSessions(host, root, { claimedNativeIds: expandedClaimed })) {
      if (seen.has(desc.external_id)) continue;
      seen.add(desc.external_id);
      descriptors.push(desc);
    }
  }
  return descriptors;
}

export function readNativeSessions(host, roots, { sessionId = null, skipNativeIds = null } = {}) {
  const sessions = [];
  const seen = new Set();
  for (const root of roots) {
    for (const session of readSingleRootSessions(host, root, sessionId, skipNativeIds)) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
    if (sessionId && sessions.length > 0) break;
  }
  return {
    sessions,
    skipped: sessions.length === 0 && sessionId ? [{ external_id: String(sessionId), reason: "no_turns" }] : [],
  };
}

export function readNativeSessionBundle(host, roots, nativeSessionId) {
  for (const root of roots) {
    const dbPath = resolveStateDbPath(host, root);
    if (!dbPath) continue;
    const allRows = sessionRows(host, {
      sourceLocation: root,
      includeTitle: true,
      includeSubagents: true,
    });
    if (!allRows.length) continue;
    const hierarchy = buildThreadHierarchy(host, allRows, dbPath);
    const row = hierarchy.rowById.get(String(nativeSessionId));
    if (!row) continue;
    const forest = buildSessionForest(host, {
      roots: [row],
      hierarchy,
      sourceLocation: root,
    });
    const rootSession = forest.get(String(row.id));
    if (!rootSession) continue;
    const children = [];
    const seen = new Set([String(row.id)]);
    for (const desc of collectDescendantSessions(String(row.id), hierarchy, forest)) {
      if (seen.has(desc.external_id)) continue;
      seen.add(desc.external_id);
      children.push(desc);
    }
    return { root: rootSession, children };
  }
  return null;
}
