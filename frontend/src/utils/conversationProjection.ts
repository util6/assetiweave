import type { ConversationContentNode, ConversationTurn } from "../types";

/** 单轮 DTO 的读取面：一轮对话及其投影出的内容节点。 */
interface ConversationTurnProjectionSource {
  turn: ConversationTurn;
  projected_content_nodes: ConversationContentNode[];
}

const CONTENT_PREVIEW_ROLES = new Set([
  "answer",
  "result",
  "tool",
  "command",
  "code",
]);

export function conversationTurnTitle(
  detail: ConversationTurnProjectionSource,
): string | null {
  const turn = detail.turn;
  const title = turn.title?.trim();
  if (title) return title;

  return firstNonEmptyLine(turn.prompt);
}

export function conversationTurnPreview(
  detail: ConversationTurnProjectionSource,
): string | null {
  const node =
    detail.projected_content_nodes.find((candidate) => {
      const role =
        candidate.semantic_role ?? contentNodeKindSuffix(candidate.node_type);
      return CONTENT_PREVIEW_ROLES.has(role) && candidate.content.trim();
    }) ??
    detail.projected_content_nodes.find((candidate) =>
      candidate.content.trim(),
    );

  if (node) return firstNonEmptyLine(node.content);
  return firstNonEmptyLine(detail.turn.prompt);
}

export function conversationContentNodePresentationKind(
  node: ConversationContentNode,
): string {
  const role = node.semantic_role?.trim();
  if (role && CONTENT_PREVIEW_ROLES.has(role)) return role;
  return contentNodeKindSuffix(node.node_type);
}

function contentNodeKindSuffix(kind: string) {
  return kind.includes(".") ? kind.slice(kind.lastIndexOf(".") + 1) : kind;
}

function firstNonEmptyLine(value: string) {
  return (
    value
      .split(/\r?\n/)
      .find((line) => line.trim())
      ?.trim() ?? null
  );
}
