import { applyTextBudgets } from "../../lib/text-budget.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { rowIsSubagent } from "../../domain/subagents.mjs";
import {
  buildThreadHierarchy,
  listSessions as listCodexSessions,
  resolveStateDbPath,
  sessionRows,
} from "./sqlite-threads.mjs";
import {
  buildSessionForest,
  collectDescendantSessions,
  topAncestorId,
} from "./session-forest.mjs";

/**
 * 【会话读取入口 & 核心格式化流水线】：
 * 供 Rust 侧 `read_session` IPC 方法调用。
 * 负责从 SQLite 读取会话元数据，定位对应 JSONL 文件，同步读取日志内容，
 * 依次触发：JSONL 逐行拆解 -> 消息/指令分发 -> 结构化卡片生成 -> 文本压缩与配额限制，
 * 最终输出符合规范的标准 Session 对象数组。
 *
 * @param {object} [options={}]
 * @param {string|null} [options.sourceLocation=null] - 数据源路径
 * @param {string|null} [options.sessionId=null] - 指定读取的会话 ID
 * @returns {Array<object>} 解析并完成卡片映射与配额限制后的 Session 对象数组
 */
export function readSession({ sourceLocation = null, sessionId = null } = {}) {
  const requestedSessionId = sessionId ?? null;
  const dbPath = resolveStateDbPath(sourceLocation);
  if (!dbPath) return [];

  const rows = sessionRows({ sourceLocation, includeTitle: true, includeSubagents: true });
  if (!rows.length) return [];
  const hierarchy = buildThreadHierarchy(rows, dbPath);
  const rootRows = rows.filter((row) => !rowIsSubagent(row));
  const orphanSubagents = rows.filter((row) => rowIsSubagent(row));

  const sessionsById = buildSessionForest({
    roots: requestedSessionId == null ? rootRows : [],
    hierarchy,
    sourceLocation,
  });

  const finish = (session) => {
    if (!session) return null;
    const carded = finalizeStructuredContentCards(session);
    return applyTextBudgets(carded);
  };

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
      pushSession(finish(session));
      for (const descendant of collectDescendantSessions(String(root.id), hierarchy, sessionsById)) {
        pushSession(finish(descendant));
      }
    }
    for (const orphan of orphanSubagents) {
      if (sessionsById.has(String(orphan.id))) continue;
      const standalone = buildSessionForest({ roots: [orphan], hierarchy, sourceLocation }).get(String(orphan.id));
      if (standalone) pushSession(finish(standalone));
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
    return [finish(targetSession)];
  }
  return [
    finish(targetSession),
    ...collectDescendantSessions(String(requestedRow.id), hierarchy, effectiveSessions)
      .map((session) => finish(session)),
  ].filter(Boolean);
}

export function createCodexHost() {
  return {
    listSessions: (sourceLocation = null) => listCodexSessions(sourceLocation),
    readSession: ({ sourceLocation = null, sessionId = null } = {}) =>
      readSession({ sourceLocation, sessionId }),
  };
}
