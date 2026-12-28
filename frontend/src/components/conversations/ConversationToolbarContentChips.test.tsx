/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
} from "../../types";
import {
  ConversationCardKindRegistryProvider,
  buildConversationCardRegistry,
  type ConversationCardKindAdapterSource,
} from "./ConversationCardKindRegistry";
import { ConversationDetailToolbar } from "../../pages/conversations/ConversationDetailToolbar";
import {
  ConversationToolbarContentChips,
  conversationContentToolbarOptions,
  truncateConversationContentOptions,
} from "./ConversationToolbarContentChips";
import { DEFAULT_CONVERSATION_CONTENT_CARD_COLORS } from "../../store/settings/settingsSchema";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function definition(
  id: string,
  semanticRole: string | null,
  label: string,
  renderer: ConversationCardRenderer,
): ConversationCardKindDefinition {
  return {
    id,
    semantic_role: semanticRole,
    label,
    default_renderer: renderer,
    allowed_renderers: [renderer],
  };
}

function adapter(
  id: string,
  name: string,
  cardKinds: ConversationCardKindDefinition[],
): ConversationCardKindAdapterSource {
  return { id, name, card_kinds: cardKinds };
}

const antigravity = adapter("antigravity", "Antigravity", [
  definition("antigravity.answer", "answer", "Answer", "markdown"),
  definition("antigravity.tool", "tool", "Tool", "plain"),
  definition("antigravity.file-change", "file-change", "文件更改", "diff"),
  definition("antigravity.mcp", "mcp", "MCP", "json"),
]);

const codex = adapter("codex", "Codex", [
  definition("codex.answer", "answer", "Answer", "markdown"),
  definition("codex.tool", "tool", "Tool", "plain"),
  definition("codex.file-change", "file-change", "文件更改", "diff"),
  definition("codex.skill", "skill", "Skill", "path"),
  definition("codex.skill-content", "skill", "Skill 内容", "markdown"),
]);

const groups = buildConversationCardRegistry([antigravity, codex]).groups;

function optionKeys(
  contentTypeCounts: Record<string, number>,
  order: readonly string[] = [],
) {
  return conversationContentToolbarOptions({
    answerLabel: "回答文字",
    contentCardOrder: order,
    contentTypeCounts,
    groups,
    t,
  }).map((option) => option.key);
}

describe("conversationContentToolbarOptions", () => {
  it("dedupes aggregate counts and orders answer, shared, scoped and leftovers", () => {
    expect(
      optionKeys({
        answer: 1,
        "antigravity.file-change": 2,
        "codex.file-change": 1,
        tool: 3,
        mcp: 1,
        "codex.skill": 2,
        prompt_envelope: 1,
      }),
    ).toEqual([
      "answer",
      "file-change",
      "tool",
      "mcp",
      "skill",
      "prompt_envelope",
    ]);
  });

  it("sums counts sharing an aggregate key and folds legacy member keys into their group", () => {
    const options = conversationContentToolbarOptions({
      answerLabel: "回答文字",
      contentCardOrder: [],
      contentTypeCounts: {
        answer: 1,
        "antigravity.file-change": 2,
        "codex.file-change": 1,
        "codex.skill": 2,
        "codex.skill-content": 1,
      },
      groups,
      t,
    });

    expect(options.map((option) => [option.key, option.count])).toEqual([
      ["answer", 1],
      ["file-change", 3],
      ["skill", 3],
    ]);
    expect(options.map((option) => option.label)).toEqual([
      "回答文字",
      "文件更改",
      "Codex · Skill",
    ]);
  });

  it("applies the global custom order first and appends missing types in default order", () => {
    expect(
      optionKeys({ answer: 1, "file-change": 1, tool: 1, mcp: 1 }, [
        "mcp",
        "unknown-saved-key",
        "tool",
      ]),
    ).toEqual(["mcp", "tool", "answer", "file-change"]);
  });

  it("matches normalized hyphenated custom order keys to underscore card kinds like prompt_envelope", () => {
    expect(
      optionKeys({ answer: 2, tool: 1, prompt_envelope: 3 }, [
        "prompt-envelope",
        "tool",
      ]),
    ).toEqual(["prompt_envelope", "tool", "answer"]);
  });

  it("does not double-count shared groups when multiple adapters share stripped member ids", () => {
    const sharedMemberGroups = buildConversationCardRegistry([
      adapter("antigravity", "Antigravity", [
        definition("antigravity.skill-content", "skill", "Skill", "markdown"),
      ]),
      adapter("codex", "Codex", [
        definition("codex.skill-content", "skill", "Skill 内容", "markdown"),
      ]),
    ]).groups;

    const options = conversationContentToolbarOptions({
      answerLabel: "回答文字",
      contentCardOrder: [],
      contentTypeCounts: { "skill-content": 2 },
      groups: sharedMemberGroups,
      t,
    });
    expect(options).toHaveLength(1);
    expect(options[0]?.key).toBe("skill");
    expect(options[0]?.count).toBe(2);
  });

  it("omits types that do not exist in the current scope so later types backfill", () => {
    expect(optionKeys({ answer: 1, "file-change": 2, mcp: 1 })).toEqual([
      "answer",
      "file-change",
      "mcp",
    ]);
  });
});

describe("truncateConversationContentOptions", () => {
  const options = ["a", "b", "c", "d"];

  it("shows only the first N inline and folds the rest when there are more than N types", () => {
    expect(truncateConversationContentOptions(options, 2)).toEqual({
      foldedOptions: ["c", "d"],
      inlineOptions: ["a", "b"],
    });
  });

  it("shows every present type inline and folds nothing when there are at most N types", () => {
    expect(truncateConversationContentOptions(options, 4)).toEqual({
      foldedOptions: [],
      inlineOptions: options,
    });
    expect(truncateConversationContentOptions(options, 8)).toEqual({
      foldedOptions: [],
      inlineOptions: options,
    });
  });

  it("renders no inline chips when the limit is zero", () => {
    expect(truncateConversationContentOptions(options, 0)).toEqual({
      foldedOptions: options,
      inlineOptions: [],
    });
  });
});

describe("ConversationToolbarContentChips", () => {
  const counts = {
    answer: 2,
    "codex.file-change": 3,
    tool: 1,
    "codex.skill": 2,
  };

  function renderChips({
    filterTrigger,
    limit = 2,
    onChange = vi.fn(),
    order = [],
    visibility = {},
  }: {
    filterTrigger?: ReactNode;
    limit?: number;
    onChange?: (type: string, checked: boolean) => void;
    order?: string[];
    visibility?: Record<string, boolean>;
  } = {}) {
    return render(
      <ConversationCardKindRegistryProvider>
        <ConversationToolbarContentChips
          contentCardOrder={order}
          contentCardToolbarLimit={limit}
          contentTypeCounts={counts}
          filterTrigger={filterTrigger}
          onChange={onChange}
          t={t}
          visibility={visibility}
        />
      </ConversationCardKindRegistryProvider>,
    );
  }

  it("renders Top-N chips with counts and switch semantics, and toggles write an explicit override", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const onChange = vi.fn();
    renderChips({ limit: 2, onChange });
    await act(async () => undefined);

    const switches = screen.getAllByRole("switch");
    expect(switches).toHaveLength(2);
    const answerChip = screen.getByRole("switch", {
      name: "显示或隐藏回答文字（2 张卡片）",
    });
    const fileChangeChip = screen.getByRole("switch", {
      name: "显示或隐藏文件更改（3 张卡片）",
    });
    expect(answerChip.getAttribute("aria-checked")).toBe("true");
    expect(fileChangeChip.getAttribute("aria-checked")).toBe("true");
    expect(fileChangeChip.textContent).toContain("文件更改");
    expect(fileChangeChip.textContent).toContain("3");
    expect(fileChangeChip.className).toContain("rounded-full");
    // Folded types are not rendered inline even though they exist in scope.
    expect(screen.queryByRole("switch", { name: /工具调用/ })).toBeNull();
    expect(screen.queryByRole("switch", { name: /Codex · Skill/ })).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();

    fireEvent.click(fileChangeChip);
    expect(onChange).toHaveBeenCalledWith("file-change", false);
  });

  it("shows every present type when the limit is not exceeded and honors a custom order", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    renderChips({ limit: 4, order: ["tool", "answer"] });
    await act(async () => undefined);

    const switches = screen.getAllByRole("switch");
    expect(switches).toHaveLength(4);
    // Custom order "tool" first, then "answer", then the remaining default order.
    expect(switches[0]?.getAttribute("aria-label")).toContain("Tool");
    expect(switches[1]?.getAttribute("aria-label")).toContain("回答文字");
    expect(switches[2]?.getAttribute("aria-label")).toContain("文件更改");
    expect(switches[3]?.getAttribute("aria-label")).toContain("Codex · Skill");
  });

  it("reads hidden state from the effective visibility map and toggles it back on", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const onChange = vi.fn();
    renderChips({
      limit: 4,
      onChange,
      visibility: {
        answer: true,
        "file-change": true,
        skill: true,
        tool: false,
      },
    });
    await act(async () => undefined);

    const toolChip = screen.getByRole("switch", {
      name: "显示或隐藏Tool（1 张卡片）",
    });
    expect(toolChip.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(toolChip);
    expect(onChange).toHaveBeenCalledWith("tool", true);
  });

  it("renders no inline chips and no dead button when limit is zero without a filterTrigger slot", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const { container } = renderChips({ limit: 0 });
    await act(async () => undefined);

    expect(screen.queryAllByRole("switch")).toHaveLength(0);
    expect(screen.queryByRole("button")).toBeNull();
    expect(container.firstChild).toBeNull();
  });

  it("renders only the provided filterTrigger slot without a separator when the toolbar limit is zero", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const { container } = renderChips({
      filterTrigger: (
        <button aria-label="打开内容卡片筛选器" type="button">
          筛选
        </button>
      ),
      limit: 0,
    });
    await act(async () => undefined);

    expect(screen.queryAllByRole("switch")).toHaveLength(0);
    expect(
      screen.getByRole("button", { name: "打开内容卡片筛选器" }),
    ).toBeTruthy();
    expect(container.querySelector(".w-px")).toBeNull();
  });

  it("places the filterTrigger on the left before all inline chips", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    renderChips({
      filterTrigger: (
        <button aria-label="打开内容卡片筛选器" type="button">
          筛选
        </button>
      ),
      limit: 2,
    });
    await act(async () => undefined);

    const trigger = screen.getByRole("button", { name: "打开内容卡片筛选器" });
    const firstSwitch = screen.getAllByRole("switch")[0]!;
    expect(
      trigger.compareDocumentPosition(firstSwitch) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });
});

describe("ConversationDetailToolbar", () => {
  it("places the filter trigger on the left of compact chips and before the export action", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    render(
      <ConversationCardKindRegistryProvider>
        <ConversationDetailToolbar
          backLabel="返回"
          backText="返回"
          contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          contentCardOrder={[]}
          contentCardToolbarLimit={1}
          contentTypeCounts={{ answer: 2, "codex.file-change": 1 }}
          contentVisibility={{ answer: true, "file-change": true }}
          onBack={vi.fn()}
          onContentVisibilityChange={vi.fn()}
          onExport={vi.fn()}
          onOpenContentCardSettings={vi.fn()}
          onResetContentVisibility={vi.fn()}
          onReturnToBrowser={vi.fn()}
          showBrowserShortcut={false}
          t={t}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    const trigger = screen.getByRole("button", { name: "筛选" });
    const switches = screen.getAllByRole("switch");
    expect(switches).toHaveLength(1);
    expect(
      trigger.compareDocumentPosition(switches[0]!) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "导出 Markdown" })).toBeTruthy();
  });

  it("dynamically collapses secondary buttons and chips at narrow widths and lights folded dot for hidden folded types", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const { container } = render(
      <ConversationCardKindRegistryProvider>
        <ConversationDetailToolbar
          backLabel="返回"
          backText="返回"
          containerWidthOverride={360}
          contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          contentCardOrder={[]}
          contentCardToolbarLimit={4}
          contentTypeCounts={{
            answer: 2,
            "codex.file-change": 3,
            tool: 1,
            "codex.skill": 2,
          }}
          contentVisibility={{
            answer: true,
            "file-change": true,
            tool: false,
            skill: true,
          }}
          onBack={vi.fn()}
          onContentVisibilityChange={vi.fn()}
          onExport={vi.fn()}
          onOpenContentCardSettings={vi.fn()}
          onResetContentVisibility={vi.fn()}
          onReturnToBrowser={vi.fn()}
          showBrowserShortcut
          t={t}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    const leading = container.querySelector("[data-toolbar-leading]");
    expect(leading?.className).not.toContain("overflow-x-auto");
    expect(leading?.className).not.toContain("toolbar-overflow-viewport");

    const browserButton = screen.getByRole("button", {
      name: messages.zh["conversation.session.openBrowser"],
    });
    const exportButton = screen.getByRole("button", { name: "导出 Markdown" });
    expect(browserButton.getAttribute("data-toolbar-collapsed")).toBe("true");
    expect(exportButton.getAttribute("data-toolbar-collapsed")).toBe("true");

    // Inline chips shrink below user limit (4), folding `tool` (hidden) into the popover.
    expect(screen.queryAllByRole("switch").length).toBeLessThan(4);
    const trigger = screen.getByRole("button", { name: /^筛选/ });
    expect(
      trigger.querySelector("[data-content-filter-folded-dot]"),
    ).not.toBeNull();
  });
});

const t: Translator = (key, params) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}
