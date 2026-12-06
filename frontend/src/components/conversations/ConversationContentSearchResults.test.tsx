/* @vitest-environment jsdom */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConversationSearchHit } from "../../types";
import { DEFAULT_CONVERSATION_CONTENT_CARD_COLORS } from "../../store/settings/settingsSchema";
import type { ConversationSearchResultState } from "../../hooks/conversations/useConversationsController";
import { ConversationContentSearchResults } from "./ConversationContentSearchResults";
import { ConversationCardKindRegistryProvider } from "./ConversationCardKindRegistry";

const listAdapters = vi.hoisted(() => vi.fn());

vi.mock("../../services/conversations", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("../../services/conversations")>();
  return { ...actual, listConversationAdapters: listAdapters };
});

afterEach(cleanup);

const t = (key: string) => key;

function hit(cardType: string, adapterId: string, blockId: string) {
  return {
    block_id: blockId,
    card_type: cardType,
    part_id: `part-${blockId}`,
    score: 1,
    session: {
      adapter_id: adapterId,
      id: `session-${adapterId}`,
      title: "Session",
      turn_count: 1,
    },
    snippet: `snippet ${blockId}`,
    turn_index: 0,
    turn_id: "turn-1",
  } as unknown as ConversationSearchHit;
}

const hits = [
  hit("codex.skill", "codex", "a"),
  hit("cursor.skill", "cursor", "b"),
  hit("cursor.checkpoint", "cursor", "c"),
];

function resultState(): ConversationSearchResultState {
  return {
    cardKinds: ["codex.skill", "cursor.skill", "cursor.checkpoint"],
    hits,
    includePrompts: false,
    query: "diff",
    recordKind: "session",
    semanticRoles: ["skill"],
    totalCount: hits.length,
  };
}

async function renderResults(
  overrides: Partial<Parameters<typeof ConversationContentSearchResults>[0]> = {},
) {
  const props = {
    contentCardColors: DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
    includePrompts: false,
    loading: false,
    onCardKindToggle: vi.fn(),
    onOpenHit: vi.fn(),
    onPromptToggle: vi.fn(),
    onSemanticRoleToggle: vi.fn(),
    onShowAllCardTypes: vi.fn(),
    result: resultState(),
    selectedCardKinds: [] as string[],
    selectedSemanticRoles: [] as string[],
    t,
    ...overrides,
  };
  render(
    <ConversationCardKindRegistryProvider>
      <ConversationContentSearchResults {...props} />
    </ConversationCardKindRegistryProvider>,
  );
  await act(async () => undefined);
  return props;
}

describe("ConversationContentSearchResults filter chips", () => {
  beforeEach(() => {
    listAdapters.mockReset().mockResolvedValue([
      {
        id: "codex",
        name: "Codex",
        card_kinds: [
          {
            allowed_renderers: ["markdown"],
            default_renderer: "markdown",
            id: "codex.skill",
            label: "Skill",
            semantic_role: "skill",
          },
        ],
      },
      {
        id: "cursor",
        name: "Cursor",
        card_kinds: [
          {
            allowed_renderers: ["markdown"],
            default_renderer: "markdown",
            id: "cursor.skill",
            label: "Skill",
            semantic_role: "skill",
          },
          {
            allowed_renderers: ["json"],
            default_renderer: "json",
            id: "cursor.checkpoint",
            label: "Checkpoint",
          },
        ],
      },
    ]);
  });

  it("renders one shared pill for a cross-host kind with the summed count", async () => {
    await renderResults();

    const sharedPills = screen.getAllByRole("button", { name: "Skill" });
    expect(sharedPills).toHaveLength(1);
    expect(sharedPills[0]?.textContent).toContain("2");
    expect(sharedPills[0]?.dataset.searchFilterChannel).toBe("semantic_roles");
  });

  it("keeps a single-host kind on its own host-labelled pill", async () => {
    await renderResults();

    const scopedPills = screen.getAllByRole("button", {
      name: /Cursor · Checkpoint/,
    });
    expect(scopedPills).toHaveLength(1);
    expect(scopedPills[0]?.dataset.searchFilterChannel).toBe("card_kinds");
  });

  it("keeps the Prompt and Answer skeletons apart from process chips", async () => {
    await renderResults({ includePrompts: true });

    const promptChip = screen.getByRole("button", {
      name: "conversation.search.card.prompt",
    });
    const answerChip = screen.getByRole("button", {
      name: "conversation.content.answer",
    });
    expect(promptChip.dataset.searchFilterChannel).toBe("card_kinds");
    expect(answerChip.dataset.searchFilterChannel).toBe("card_kinds");
    expect(promptChip.dataset.searchFilterChip).toBe("prompt");
    expect(answerChip.dataset.searchFilterChip).toBe("answer");
  });

  it("routes a shared pill toggle into the semantic role channel", async () => {
    const props = await renderResults();

    fireEvent.click(screen.getByRole("button", { name: "Skill" }));

    expect(props.onSemanticRoleToggle).toHaveBeenCalledWith("skill");
    expect(props.onCardKindToggle).not.toHaveBeenCalled();
  });

  it("routes a host-only pill toggle into the raw card kind channel", async () => {
    const props = await renderResults();

    fireEvent.click(
      screen.getByRole("button", { name: /Cursor · Checkpoint/ }),
    );

    expect(props.onCardKindToggle).toHaveBeenCalledWith("cursor.checkpoint");
    expect(props.onSemanticRoleToggle).not.toHaveBeenCalled();
  });

  it("groups hits by aggregate key while keeping every raw hit", async () => {
    const { container } = render(
      <ConversationCardKindRegistryProvider>
        <ConversationContentSearchResults
          contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          includePrompts={false}
          loading={false}
          onCardKindToggle={vi.fn()}
          onOpenHit={vi.fn()}
          onPromptToggle={vi.fn()}
          onSemanticRoleToggle={vi.fn()}
          onShowAllCardTypes={vi.fn()}
          result={resultState()}
          selectedCardKinds={[]}
          selectedSemanticRoles={[]}
          t={t}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    const groups = [
      ...container.querySelectorAll("[data-search-hit-group]"),
    ].map((node) => node.getAttribute("data-search-hit-group"));
    expect(groups).toEqual(["checkpoint", "skill"]);

    const skillGroup = container.querySelector(
      '[data-search-hit-group="skill"]',
    );
    expect(skillGroup?.querySelectorAll("[data-search-hit]")).toHaveLength(2);
  });

  it("renders localized aggregate group labels on hit badges without repeating host prefix", async () => {
    listAdapters.mockResolvedValue([
      {
        id: "antigravity",
        name: "Antigravity",
        card_kinds: [
          {
            allowed_renderers: ["json"],
            default_renderer: "json",
            id: "antigravity.mcp",
            label: "MCP",
            labels: { zh: "MCP 工具", en: "MCP Tools" },
            semantic_role: "mcp",
          },
        ],
      },
    ]);

    const { container } = render(
      <ConversationCardKindRegistryProvider locale="zh">
        <ConversationContentSearchResults
          contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          includePrompts={false}
          loading={false}
          onCardKindToggle={vi.fn()}
          onOpenHit={vi.fn()}
          onPromptToggle={vi.fn()}
          onSemanticRoleToggle={vi.fn()}
          onShowAllCardTypes={vi.fn()}
          result={{
            cardKinds: ["antigravity.mcp"],
            hits: [hit("antigravity.mcp", "antigravity", "m1")],
            includePrompts: false,
            query: "mcp",
            recordKind: "session",
            semanticRoles: [],
            totalCount: 1,
          }}
          selectedCardKinds={[]}
          selectedSemanticRoles={[]}
          t={t}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    const badge = container.querySelector(
      '[data-search-card-type-badge="antigravity.mcp"]',
    );
    expect(badge?.textContent).toBe("MCP 工具");
  });

  it("routes welcome quick-hint process cards to semantic_roles when shared or undeclared", async () => {
    const props = await renderResults({ result: null });

    fireEvent.click(
      screen.getByRole("button", {
        name: /conversation\.search\.quickHints\.command\.label/,
      }),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: /conversation\.search\.quickHints\.code\.label/,
      }),
    );

    expect(props.onSemanticRoleToggle).toHaveBeenNthCalledWith(1, "command");
    expect(props.onSemanticRoleToggle).toHaveBeenNthCalledWith(2, "code");
    expect(props.onCardKindToggle).not.toHaveBeenCalled();
  });
});
