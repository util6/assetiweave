/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import { DEFAULT_CONVERSATION_CONTENT_CARD_COLORS } from "../../store/settings/settingsSchema";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
  ConversationContentVisibility,
} from "../../types";
import {
  ConversationCardKindRegistryProvider,
  type ConversationCardKindAdapterSource,
} from "./ConversationCardKindRegistry";
import { ConversationExportDialog } from "./ConversationExportDialog";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

beforeEach(() => {
  listAdapters.mockReset();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function definition(
  id: string,
  semanticRole: string,
  label: string,
  renderer: ConversationCardRenderer = "markdown",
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

const primaryAdapters = [
  adapter("antigravity", "Antigravity", [
    definition("antigravity.answer", "answer", "Answer"),
    definition("antigravity.tool", "tool", "Tool", "plain"),
    definition("antigravity.file-change", "file-change", "文件更改", "diff"),
    definition("antigravity.mcp", "mcp", "MCP", "json"),
  ]),
  adapter("codex", "Codex", [
    definition("codex.answer", "answer", "Answer"),
    definition("codex.tool", "tool", "Tool", "plain"),
    definition("codex.file-change", "file-change", "文件更改", "diff"),
    definition("codex.skill", "skill", "Skill", "path"),
    definition("codex.skill-content", "skill", "Skill 内容"),
  ]),
];

const primaryCounts = {
  answer: 2,
  "antigravity.file-change": 2,
  "codex.file-change": 1,
  mcp: 1,
  "codex.skill": 2,
  tool: 3,
};

const allPrimaryVisible: ConversationContentVisibility = {
  answer: true,
  "file-change": true,
  mcp: true,
  skill: true,
  tool: true,
};

interface RenderOptions {
  availableTypes?: readonly string[];
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts?: Readonly<Record<string, number>>;
  defaultVisibility?: Record<string, boolean>;
  onConfirm?: () => Promise<void>;
  visibility?: ConversationContentVisibility;
}

async function renderExportDialog({
  availableTypes = ["answer", "tool", "file-change", "mcp", "skill"],
  contentCardOrder = [],
  contentTypeCounts = primaryCounts,
  defaultVisibility = {},
  onConfirm = async () => undefined,
  visibility = allPrimaryVisible,
}: RenderOptions = {}) {
  const onVisibilityChange = vi.fn<(type: string, checked: boolean) => void>();
  listAdapters.mockResolvedValue(primaryAdapters);
  render(
    <ConversationCardKindRegistryProvider>
      <ConversationExportDialog
        availableTypes={availableTypes}
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        contentCardOrder={contentCardOrder}
        contentTypeCounts={contentTypeCounts}
        defaultVisibility={defaultVisibility}
        exporting={false}
        mode="session"
        onClose={vi.fn()}
        onConfirm={onConfirm}
        onOutputRootChange={vi.fn()}
        onPickOutputRoot={async () => null}
        onVisibilityChange={onVisibilityChange}
        outputRoot="/tmp/conversation-export"
        turnCount={2}
        t={t}
        visibility={visibility}
      />
    </ConversationCardKindRegistryProvider>,
  );
  await act(async () => undefined);
  return {
    dialog: await screen.findByRole("dialog", { name: "导出 Markdown" }),
    onConfirm,
    onVisibilityChange,
  };
}

function rowLabels(dialog: HTMLElement): string[] {
  return within(dialog)
    .getAllByRole("listitem")
    .map((row) => row.getAttribute("aria-label") ?? "");
}

describe("ConversationExportDialog flat content filter panel", () => {
  it("lays out every available type in global order with color dots, counts, badges and no secondary popover", async () => {
    const { dialog } = await renderExportDialog({
      contentCardOrder: ["tool", "answer"],
      defaultVisibility: { "file-change": false },
      visibility: {
        answer: true,
        "file-change": false,
        mcp: true,
        skill: false,
        tool: true,
      },
    });

    expect(rowLabels(dialog)).toEqual([
      "Tool",
      "回答文字",
      "文件更改",
      "Antigravity · MCP",
      "Codex · Skill",
    ]);
    expect(within(dialog).getByText("3/5 显示中")).toBeTruthy();

    expect(
      within(dialog)
        .getByRole("checkbox", { name: "显示或隐藏回答文字（2 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      within(dialog)
        .getByRole("checkbox", { name: "显示或隐藏Tool（3 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      within(dialog)
        .getByRole("checkbox", { name: "显示或隐藏文件更改（3 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    expect(
      within(dialog)
        .getByRole("checkbox", {
          name: "显示或隐藏Antigravity · MCP（1 张卡片）",
        })
        .getAttribute("aria-checked"),
    ).toBe("true");
    expect(
      within(dialog)
        .getByRole("checkbox", { name: "显示或隐藏Codex · Skill（2 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");

    const rows = within(dialog).getAllByRole("listitem");
    for (const row of rows) {
      expect(
        row.querySelector('span[aria-hidden="true"][style]'),
      ).not.toBeNull();
      expect(row.querySelector("svg")).not.toBeNull();
    }
    expect(
      within(dialog).getByRole("listitem", { name: "文件更改" }).textContent,
    ).toContain("默认隐藏");
    expect(
      within(dialog).getByRole("listitem", { name: "Codex · Skill" })
        .textContent,
    ).toContain("宿主专属");

    // Flat panel form: never a nested filter popover, trigger or Top-N separator.
    expect(dialog.querySelector("[data-content-filter-popover]")).toBeNull();
    expect(screen.queryByRole("dialog", { name: "内容卡片筛选" })).toBeNull();
    expect(screen.queryByRole("separator")).toBeNull();
    expect(within(dialog).queryByRole("button", { name: /^筛选/ })).toBeNull();
  });

  it("runs select all, answer only, invert, isolate and restore defaults against the export draft", async () => {
    const { dialog, onVisibilityChange } = await renderExportDialog({
      defaultVisibility: { mcp: false, tool: false },
      visibility: {
        answer: true,
        "file-change": false,
        mcp: false,
        skill: true,
        tool: true,
      },
    });

    fireEvent.click(within(dialog).getByRole("button", { name: "全选" }));
    expect(onVisibilityChange.mock.calls).toEqual([
      ["file-change", true],
      ["mcp", true],
    ]);

    onVisibilityChange.mockClear();
    fireEvent.click(within(dialog).getByRole("button", { name: "仅看回答" }));
    expect(onVisibilityChange.mock.calls).toEqual([
      ["tool", false],
      ["skill", false],
    ]);

    onVisibilityChange.mockClear();
    fireEvent.click(within(dialog).getByRole("button", { name: "反选" }));
    expect(onVisibilityChange.mock.calls).toEqual([
      ["answer", false],
      ["file-change", true],
      ["tool", false],
      ["mcp", true],
      ["skill", false],
    ]);

    onVisibilityChange.mockClear();
    fireEvent.click(within(dialog).getByRole("button", { name: "仅看Tool" }));
    expect(onVisibilityChange.mock.calls).toEqual([
      ["answer", false],
      ["skill", false],
    ]);

    onVisibilityChange.mockClear();
    fireEvent.click(within(dialog).getByRole("button", { name: "恢复默认" }));
    expect(onVisibilityChange.mock.calls).toEqual([
      ["file-change", true],
      ["tool", false],
    ]);
  });

  it("does not truncate available types or render the folded separator above the toolbar limit", async () => {
    const manyCounts = {
      answer: 1,
      "antigravity.command": 1,
      "antigravity.file-change": 2,
      "antigravity.mcp": 1,
      "codex.plan": 1,
      "codex.skill": 2,
      "codex.skill-content": 1,
      tool: 3,
    };
    const { dialog } = await renderExportDialog({
      availableTypes: Object.keys(manyCounts),
      contentTypeCounts: manyCounts,
    });

    expect(rowLabels(dialog)).toHaveLength(7);
    expect(screen.queryByRole("separator")).toBeNull();
    expect(
      within(dialog).getByRole("checkbox", {
        name: "显示或隐藏Tool（3 张卡片）",
      }),
    ).toBeTruthy();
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
