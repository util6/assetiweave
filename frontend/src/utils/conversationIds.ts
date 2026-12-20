const conversationHashPattern = /(?:^|[^a-f0-9])([a-f0-9]{64})(?![a-f0-9])/i;
const legacyConversationHashPattern =
  /(?:^|[^a-f0-9])([a-f0-9]{12,})(?![a-f0-9])/i;

export const CONVERSATION_SHORT_ID_QUERY_PATTERN = /^[0-9a-f]{8,32}$/i;

export function isConversationShortIdQuery(value: string): boolean {
  return CONVERSATION_SHORT_ID_QUERY_PATTERN.test(value.trim());
}

export function conversationIdFragment(value: string) {
  const normalized = value.trim().toLowerCase();
  const hash =
    normalized.match(conversationHashPattern)?.[1] ??
    normalized.match(legacyConversationHashPattern)?.[1];
  const fragment = (hash ?? normalized).slice(0, 8);
  const nodeOrder = normalized.match(/-node-(\d+)$/)?.[1];
  return nodeOrder === undefined ? fragment : `${fragment}:n${nodeOrder}`;
}

/**
 * 会话应用 id 的规范化：把 `codebuddy` / `code-buddy` / `workbuddy` / `work-buddy`
 * 这几个历史别名统一收敛到 `codebuddy`，其余 id 原样返回。
 */
export function canonicalConversationAppId(adapterId: string): string {
  const normalized = adapterId.toLowerCase().replace(/_/g, "-");
  if (
    normalized === "codebuddy" ||
    normalized === "code-buddy" ||
    normalized === "workbuddy" ||
    normalized === "work-buddy"
  ) {
    return "codebuddy";
  }
  return adapterId;
}
