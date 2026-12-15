/* @vitest-environment jsdom */

import { describe, expect, it } from "vitest";

import type { ConversationSearchHit } from "../../types";
import { buildConversationCardRegistry } from "./ConversationCardKindRegistry";
import {
  buildConversationSearchFilterChips,
  countHitsByKind,
  filterVisibleConversationSearchHits,
} from "./conversationSearchHelpers";

const t = (key: string) => key;

const adapters = [
  {
    id: "codex",
    name: "Codex",
    card_kinds: [
      {
        allowed_renderers: ["markdown" as const],
        default_renderer: "markdown" as const,
        icon_hint: "skill",
        id: "codex.skill",
        label: "Skill",
        semantic_role: "skill",
      },
      {
        allowed_renderers: ["json" as const],
        default_renderer: "json" as const,
        id: "codex.mcp",
        label: "MCP call",
        semantic_role: null,
      },
    ],
  },
  {
    id: "cursor",
    name: "Cursor",
    card_kinds: [
      {
        allowed_renderers: ["markdown" as const],
        default_renderer: "markdown" as const,
        icon_hint: "skill",
        id: "cursor.skill",
        label: "Skill",
        semantic_role: "skill",
      },
      {
        allowed_renderers: ["json" as const],
        default_renderer: "json" as const,
        id: "cursor.checkpoint",
        label: "Checkpoint",
        semantic_role: null,
      },
    ],
  },
];

const registry = buildConversationCardRegistry(adapters, { locale: "en" });

function hit(cardType: string, overrides: Partial<ConversationSearchHit> = {}) {
  return {
    block_id: `block-${cardType}`,
    card_type: cardType,
    snippet: `snippet for ${cardType}`,
    score: 1,
    session: {
      adapter_id: cardType.split(".")[0] ?? "codex",
      id: "session-1",
      title: "Session",
      turn_count: 1,
    },
    turn_id: "turn-1",
    ...overrides,
  } as unknown as ConversationSearchHit;
}

describe("buildConversationSearchFilterChips", () => {
  const chips = buildConversationSearchFilterChips({
    availableCardKinds: [
      "answer",
      "codex.skill",
      "cursor.skill",
      "cursor.checkpoint",
    ],
    countByKind: new Map([
      ["answer", 3],
      ["skill", 2],
      ["checkpoint", 1],
    ]),
    definitions: registry.definitions,
    groups: registry.groups,
    includePrompts: true,
    promptHitCount: 4,
    selectedCardKinds: [],
    selectedSemanticRoles: [],
    t,
  });

  it("orders the skeleton chips before the aggregated process chips", () => {
    expect(chips.map((chip) => [chip.key, chip.kind])).toEqual([
      ["prompt", "prompt"],
      ["answer", "answer"],
      ["skill", "shared"],
      ["checkpoint", "scoped"],
    ]);
  });

  it("orders sortable chips by the global card order while keeping Prompt first", () => {
    const ordered = buildConversationSearchFilterChips({
      availableCardKinds: [
        "answer",
        "codex.skill",
        "cursor.skill",
        "cursor.checkpoint",
        "codex.mcp",
      ],
      contentCardOrder: ["prompt", "skill", "checkpoint"],
      countByKind: new Map([
        ["answer", 1],
        ["skill", 2],
        ["checkpoint", 1],
        ["mcp", 1],
      ]),
      definitions: registry.definitions,
      groups: registry.groups,
      includePrompts: true,
      promptHitCount: 1,
      selectedCardKinds: [],
      selectedSemanticRoles: [],
      t,
    });

    expect(ordered.map((chip) => chip.key)).toEqual([
      "prompt",
      "skill",
      "checkpoint",
      "answer",
      "mcp",
    ]);
  });

  it("places undeclared leftover keys after declared scoped chips unless explicitly ordered", () => {
    const defaultOrdered = buildConversationSearchFilterChips({
      availableCardKinds: [
        "answer",
        "aaa-legacy",
        "codex.skill",
        "cursor.skill",
        "codex.mcp",
        "custom_trace",
      ],
      contentCardOrder: [],
      countByKind: new Map([
        ["answer", 1],
        ["aaa-legacy", 1],
        ["skill", 2],
        ["mcp", 1],
        ["custom-trace", 1],
      ]),
      definitions: registry.definitions,
      groups: registry.groups,
      includePrompts: true,
      promptHitCount: 1,
      selectedCardKinds: [],
      selectedSemanticRoles: [],
      t,
    });
    expect(defaultOrdered.map((chip) => chip.key)).toEqual([
      "prompt",
      "answer",
      "skill",
      "mcp",
      "aaa-legacy",
      "custom-trace",
    ]);

    const customOrdered = buildConversationSearchFilterChips({
      availableCardKinds: ["answer", "aaa-legacy", "codex.mcp", "custom_trace"],
      contentCardOrder: ["custom-trace", "mcp"],
      countByKind: new Map(),
      definitions: registry.definitions,
      groups: registry.groups,
      includePrompts: true,
      promptHitCount: 0,
      selectedCardKinds: [],
      selectedSemanticRoles: [],
      t,
    });
    expect(customOrdered.map((chip) => chip.key)).toEqual([
      "prompt",
      "custom-trace",
      "mcp",
      "answer",
      "aaa-legacy",
    ]);
  });

  it("collapses a cross-host kind into one shared chip carrying the summed count", () => {
    const shared = chips.filter((chip) => chip.key === "skill");
    expect(shared).toHaveLength(1);
    expect(shared[0]?.kind).toBe("shared");
    expect(shared[0]?.label).toBe("Skill");
    expect(shared[0]?.count).toBe(2);
    expect(shared[0]?.memberIds).toEqual(["codex.skill", "cursor.skill"]);
  });

  it("keeps a single-host kind on its own chip with the host identity", () => {
    const scoped = chips.find((chip) => chip.key === "checkpoint");
    expect(scoped?.kind).toBe("scoped");
    expect(scoped?.label).toContain("Cursor");
    expect(scoped?.label).toContain("Checkpoint");
    expect(scoped?.memberIds).toEqual(["cursor.checkpoint"]);
  });

  it("never folds the Answer skeleton into the process chips", () => {
    const answerChips = chips.filter((chip) => chip.key === "answer");
    expect(answerChips).toHaveLength(1);
    expect(answerChips[0]?.kind).toBe("answer");
    expect(answerChips[0]?.label).toBe("conversation.content.answer");
    expect(answerChips[0]?.count).toBe(3);
  });

  it("marks a chip active through the channel it writes to", () => {
    const sharedActive = buildConversationSearchFilterChips({
      availableCardKinds: ["codex.skill"],
      countByKind: new Map([["skill", 1]]),
      definitions: registry.definitions,
      groups: registry.groups,
      includePrompts: true,
      promptHitCount: 0,
      selectedCardKinds: [],
      selectedSemanticRoles: ["skill"],
      t,
    });
    expect(sharedActive.find((chip) => chip.key === "skill")?.active).toBe(
      true,
    );

    const scopedActive = buildConversationSearchFilterChips({
      availableCardKinds: ["cursor.checkpoint"],
      countByKind: new Map([["checkpoint", 1]]),
      definitions: registry.definitions,
      groups: registry.groups,
      includePrompts: true,
      promptHitCount: 0,
      selectedCardKinds: ["cursor.checkpoint"],
      selectedSemanticRoles: [],
      t,
    });
    expect(scopedActive.find((chip) => chip.key === "checkpoint")?.active).toBe(
      true,
    );
  });
});

describe("countHitsByKind", () => {
  it("sums hits by aggregate key instead of splitting on the raw namespaced id", () => {
    const { promptHitCount, countByKind } = countHitsByKind(
      [
        hit("prompt"),
        hit("codex.skill"),
        hit("cursor.skill"),
        hit("cursor.checkpoint"),
      ],
      registry.definitions,
    );

    expect(promptHitCount).toBe(1);
    expect(countByKind.get("skill")).toBe(2);
    expect(countByKind.get("checkpoint")).toBe(1);
    expect(countByKind.has("codex.skill")).toBe(false);
  });
});

describe("filterVisibleConversationSearchHits", () => {
  const hits = [hit("prompt"), hit("codex.skill"), hit("cursor.checkpoint")];
  const options = {
    definitions: registry.definitions,
    includePrompts: false,
    selectedCardKinds: [] as string[],
    selectedSemanticRoles: [] as string[],
  };

  it("matches a shared selection through the aggregate key", () => {
    const visible = filterVisibleConversationSearchHits(hits, {
      ...options,
      selectedSemanticRoles: ["skill"],
    });
    expect(visible.map((entry) => entry.card_type)).toEqual(["codex.skill"]);
  });

  it("matches a scoped selection through the raw member id", () => {
    const visible = filterVisibleConversationSearchHits(hits, {
      ...options,
      selectedCardKinds: ["cursor.checkpoint"],
    });
    expect(visible.map((entry) => entry.card_type)).toEqual([
      "cursor.checkpoint",
    ]);
  });

  it("unions the two channels instead of intersecting them", () => {
    const visible = filterVisibleConversationSearchHits(hits, {
      ...options,
      selectedCardKinds: ["cursor.checkpoint"],
      selectedSemanticRoles: ["skill"],
    });
    expect(visible.map((entry) => entry.card_type)).toEqual([
      "codex.skill",
      "cursor.checkpoint",
    ]);
  });

  it("keeps prompt visibility on its own skeleton switch", () => {
    const visible = filterVisibleConversationSearchHits(hits, {
      ...options,
      includePrompts: true,
      selectedSemanticRoles: ["skill"],
    });
    expect(visible.map((entry) => entry.card_type)).toEqual([
      "prompt",
      "codex.skill",
    ]);
  });
});
