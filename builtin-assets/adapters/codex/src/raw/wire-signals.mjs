/**
 * @file Codex rollout 原生 Wire 信号解码辅助（provenance 与协议帧标记）。
 */

const PROTOCOL_PROVENANCE = new Set(["agents_md", "harness", "tool", "skills"]);
const HUMAN_PROVENANCE = new Set(["user", "user.text"]);

/**
 * 从 response_item payload 解码 developer 角色与 internal_chat_message_metadata_passthrough。
 * @param {object} payload
 * @returns {{developerRole:boolean, protocolProvenance:boolean, humanProvenance:boolean, provenanceTypes:string[]}}
 */
export function codexWireFromPayload(payload) {
  const passthrough = payload?.internal_chat_message_metadata_passthrough;
  const metadata = Array.isArray(passthrough?.content_item_metadata) ? passthrough.content_item_metadata : [];
  const provenanceTypes = metadata
    .map((item) => String(item?.provenance?.type ?? "").trim().toLowerCase())
    .filter(Boolean);
  const contentKinds = Array.isArray(passthrough?.content_item_kinds)
    ? passthrough.content_item_kinds.map((kind) => String(kind ?? "").trim().toLowerCase()).filter(Boolean)
    : [];
  const tokens = [...provenanceTypes, ...contentKinds];
  const hasHuman = tokens.some((token) => HUMAN_PROVENANCE.has(token));
  const allHuman = tokens.length > 0 && tokens.every((token) => HUMAN_PROVENANCE.has(token));
  const hasProtocol = tokens.some((token) => PROTOCOL_PROVENANCE.has(token));
  return {
    developerRole: payload?.role === "developer",
    protocolProvenance: hasProtocol && !hasHuman,
    humanProvenance: allHuman,
    provenanceTypes: tokens,
  };
}

/** 读取 XML 标签内文（同名嵌套不处理，仅用于轻量协议回执）。 */
export function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

/** 读取标签开标签上的属性。 */
export function tagAttribute(text, tag, attribute) {
  const open = String(text ?? "").match(new RegExp(`<${tag}\\b([^>]*)>`, "i"));
  if (!open) return null;
  const match = open[1].match(new RegExp(`\\b${attribute}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").trim() || null;
}

export function subagentNotificationSummary(text) {
  return innerTagText(text, "summary")
    ?? innerTagText(text, "result")
    ?? innerTagText(text, "report")
    ?? String(text ?? "").trim();
}

/**
 * 判断一段文本是否为 Agent Tool 平面的异步回调（非子代理 task-notification 或后台任务回报）。
 * @param {string} text
 * @returns {boolean}
 */
export function isAgentToolNotificationText(text) {
  const value = String(text ?? "").trim();
  if (!value) return false;
  if (/^Background task completed\./i.test(value)) return true;
  return /<task-notification\b/i.test(value) && /<tool-use-id\b/i.test(value);
}
