import type { ConversationContentNode, ConversationTurn } from "../types";

/** 单轮 DTO 与页面过渡期视图模型的公共读取面。 */
interface ConversationTurnProjectionSource {
  turn?: ConversationTurn;
  turns?: ConversationTurn[];
  question?: { title?: string | null };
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
  const groupTitle = detail.question?.title?.trim();
  if (groupTitle) return groupTitle;
  const turn = detail.turn ?? detail.turns?.[0];
  if (!turn) return null;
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
  const turn = detail.turn ?? detail.turns?.[0];
  return turn ? firstNonEmptyLine(turn.prompt) : null;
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
