import { applyTextBudgets } from "../../lib/text-budget.mjs";
import { finalizeStructuredContentCards } from "../../domain/content-cards.mjs";
import { syncChildParentTurnIndices } from "../../../payload-policy.mjs";
import { listSessions as listRoutedSessions, readSession as readRoutedSession } from "../router.mjs";

function finish(session) {
  if (!session) return null;
  return applyTextBudgets(finalizeStructuredContentCards(session));
}

/**
 * 【会话读取入口 & 核心格式化流水线】：
 * 由路由层区分原生 Codex 与 T3 Code 宿主，统一完成卡片映射与文本配额限制。
 * @param {object} [options={}]
 * @param {string|null} [options.sourceLocation=null] - 数据源路径
 * @param {string|null} [options.sessionId=null] - 指定读取的会话 ID
 * @returns {Array<object>} 解析并完成卡片映射与配额限制后的 Session 对象数组
 */
export function readSession({ sourceLocation = null, sessionId = null } = {}) {
  return syncChildParentTurnIndices(readRoutedSession({ sourceLocation, sessionId }).map(finish).filter(Boolean));
}

export function listSessions(sourceLocation = null) {
  return listRoutedSessions(sourceLocation);
}

export function createCodexHost() {
  return {
    listSessions: (sourceLocation = null) => listSessions(sourceLocation),
    readSession: ({ sourceLocation = null, sessionId = null } = {}) => readSession({ sourceLocation, sessionId }),
  };
}
