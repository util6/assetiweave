import { describe, expect, it } from "vitest";
import type { ConversationTurnDetail } from "../../types";
import {
  conversationContentTypeCountsForTurns,
  conversationContentTypesForTurns,
} from "./conversationContentCardHelpers";

function turnWithNodes(
  nodes: Array<{ nodeType: string; semanticRole?: string | null }>,
): ConversationTurnDetail {
  return {
    parts: [],
    projected_content_nodes: nodes.map((node, index) => ({
      command_label: null,
      content: `${node.nodeType} ${index}`,
      cwd: null,
      exit_code: null,
      language: null,
      legacy_anchor_ids: [],
      locator: { node_order: index, part_id: `part-${index}`, turn_id: "t1" },
      node_id: `node-${index}`,
      node_order: index,
      node_type: node.nodeType,
      part_id: `part-${index}`,
      part_order: 0,
      renderer: "plain",
      role: "assistant",
      semantic_role: node.semanticRole ?? null,
      source_execution_id: null,
      status: null,
      translated_content: null,
      turn_id: "t1",
      turn_order: 0,
    })),
    turn: {
      id: "t1",
      imported_at: "2026-11-09T00:00:00Z",
      prompt: "prompt",
      session_id: "s1",
      started_at: "2026-11-09T00:00:00Z",
      title: "turn",
      turn_index: 0,
    },
  };
}

describe("conversationContentTypeCountsForTurns", () => {
  it("counts projected cards per aggregate visibility key across turns", () => {
    const turns = [
      turnWithNodes([
        { nodeType: "codex.answer", semanticRole: "answer" },
        { nodeType: "codex.tool", semanticRole: "tool" },
        { nodeType: "antigravity.tool", semanticRole: "tool" },
        { nodeType: "codex.file-change", semanticRole: "file-change" },
      ]),
      turnWithNodes([
        { nodeType: "codex.tool", semanticRole: "tool" },
        { nodeType: "codex.skill-content", semanticRole: "skill" },
      ]),
    ];

    expect(conversationContentTypeCountsForTurns(turns)).toEqual({
      answer: 1,
      "file-change": 1,
      skill: 1,
      tool: 3,
    });
    expect(conversationContentTypesForTurns(turns)).toEqual(
      Object.keys(conversationContentTypeCountsForTurns(turns)),
    );
  });
});
