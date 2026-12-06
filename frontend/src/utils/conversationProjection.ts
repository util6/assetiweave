import type { ConversationContentNode, ConversationTurn } from "../types";

/** 单轮 DTO 的读取面：一轮对话及其投影出的内容节点。 */
interface ConversationTurnProjectionSource {
  turn: ConversationTurn;
  projected_content_nodes: ConversationContentNode[];
}

function isAnswerNode(node: ConversationContentNode): boolean {
  return (
    node.semantic_role?.trim().toLowerCase() === "answer" ||
    node.node_type === "answer" ||
    node.node_type.endsWith(".answer")
  );
}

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
    detail.projected_content_nodes.find(
      (candidate) => isAnswerNode(candidate) && candidate.content.trim(),
    ) ??
    detail.projected_content_nodes.find((candidate) =>
      candidate.content.trim(),
    );

  if (node) return firstNonEmptyLine(node.content);
  return firstNonEmptyLine(detail.turn.prompt);
}

function firstNonEmptyLine(value: string) {
  return (
    value
      .split(/\r?\n/)
      .find((line) => line.trim())
      ?.trim() ?? null
  );
}
