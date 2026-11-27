import { rowIsSubagent } from "../../domain/subagents.mjs";
import {
  buildThreadHierarchy,
  resolveStateDbPath,
  sessionRows,
} from "./sqlite-threads.mjs";
import {
  buildSessionForest,
  collectDescendantSessions,
  topAncestorId,
} from "./session-forest.mjs";

/**
 * 原生 Codex 会话读取：保持原有「父会话 + 子代理会话」森林语义，
 * 额外支持传入认领屏蔽集合，命中集合的线程在列表与读取两条路径都被跳过。
 */
export function readNativeSession({ sourceLocation = null, sessionId = null, claimedNativeIds = null } = {}) {
  const requestedSessionId = sessionId ?? null;
  const dbPath = resolveStateDbPath(sourceLocation);
  if (!dbPath) return [];

  const rows = sessionRows({
    sourceLocation,
    includeTitle: true,
    includeSubagents: true,
    claimedNativeIds,
  });
  if (!rows.length) return [];
  const hierarchy = buildThreadHierarchy(rows, dbPath);
  const rootRows = rows.filter((row) => !rowIsSubagent(row));
  const orphanSubagents = rows.filter((row) => rowIsSubagent(row));

  const sessionsById = buildSessionForest({
    roots: requestedSessionId == null ? rootRows : [],
    hierarchy,
    sourceLocation,
  });

  if (requestedSessionId == null) {
    // 全量读取：所有根会话（含递归子会话）+ 无父行可挂的孤儿子会话。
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
      for (const descendant of collectDescendantSessions(String(root.id), hierarchy, sessionsById)) {
        pushSession(descendant);
      }
    }
    for (const orphan of orphanSubagents) {
      if (sessionsById.has(String(orphan.id))) continue;
      const standalone = buildSessionForest({ roots: [orphan], hierarchy, sourceLocation }).get(String(orphan.id));
      if (standalone) pushSession(standalone);
    }
    return ordered;
  }

  const requestedRow = hierarchy.rowById.get(String(requestedSessionId));
  if (!requestedRow) return [];

  // 直接读取子代理会话：连同父会话一起解析，确保 parent_turn_index / 锚点一致。
  let effectiveSessions = sessionsById;
  let targetSession = sessionsById.get(String(requestedRow.id));
  if (!targetSession) {
    const topId = topAncestorId(String(requestedRow.id), hierarchy);
    const topRow = hierarchy.rowById.get(topId);
    effectiveSessions = buildSessionForest({
      roots: topRow ? [topRow] : [requestedRow],
      hierarchy,
      sourceLocation,
    });
    targetSession = effectiveSessions.get(String(requestedRow.id));
  }
  if (!targetSession) return [];

  if (rowIsSubagent(requestedRow)) {
    return [targetSession];
  }
  return [
    targetSession,
    ...collectDescendantSessions(String(requestedRow.id), hierarchy, effectiveSessions),
  ].filter(Boolean);
}
