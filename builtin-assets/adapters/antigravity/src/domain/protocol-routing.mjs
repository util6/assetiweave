/**
 * @file Antigravity 三平面协议帧路由辅助：Agent Tool 异步通知降级为 antigravity.ambient 过程卡片。
 */
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";

const BACKGROUND_NOTIFICATION_PATTERN = /^Background task completed\./i;
const TASK_NOTIFICATION_PATTERN = /<task-notification\b/i;
const TOOL_USE_ID_PATTERN = /<tool-use-id\b/i;

/**
 * 判断一段文本是否为 Agent Tool 平面的异步回调（而非子代理汇报或人类提问）。
 * @param {string} text
 * @returns {boolean}
 */
export function isAgentToolNotificationText(text) {
  const value = String(text ?? "").trim();
  if (!value) return false;
  if (BACKGROUND_NOTIFICATION_PATTERN.test(value)) return true;
  return TASK_NOTIFICATION_PATTERN.test(value) && TOOL_USE_ID_PATTERN.test(value);
}

/**
 * 构造降级后的 antigravity.ambient 过程卡片。
 * @param {{tag?: string|null, text: string, metadata?: object}} input
 */
export function agentToolAmbientPart({ tag = null, text, metadata = {} }) {
  return buildAbsorbedProtocolPart({
    adapterPrefix: "antigravity",
    tag: tag ?? "background-task-completed",
    plane: "agent_tool",
    text,
    metadata: { route: "process_card", ...metadata },
  });
}
