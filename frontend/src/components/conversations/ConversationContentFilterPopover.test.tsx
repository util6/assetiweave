/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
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
import { ConversationDetailToolbar } from "../../pages/conversations/ConversationDetailToolbar";
import {
  ConversationCardKindRegistryProvider,
  type ConversationCardKindAdapterSource,
} from "./ConversationCardKindRegistry";
import { ConversationContentFilterPopover } from "./ConversationContentFilterPopover";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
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

const manyAdapters = [
  adapter("antigravity", "Antigravity", [
    definition("antigravity.answer", "answer", "Answer"),
    definition("antigravity.tool", "tool", "Tool", "plain"),
    definition("antigravity.file-change", "file-change", "文件更改", "diff"),
    definition("antigravity.mcp", "mcp", "MCP", "json"),
    definition("antigravity.command", "command", "命令", "command"),
  ]),
  adapter("codex", "Codex", [
    definition("codex.answer", "answer", "Answer"),
    definition("codex.tool", "tool", "Tool", "plain"),
    definition("codex.file-change", "file-change", "文件更改", "diff"),
    definition("codex.skill", "skill", "Skill", "path"),
    definition("codex.skill-content", "skill", "Skill 内容"),
    definition("codex.plan", "plan", "计划", "plain"),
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

const manyCounts = {
  answer: 2,
  "antigravity.command": 1,
  "antigravity.file-change": 2,
  "antigravity.mcp": 1,
  "codex.plan": 1,
  "codex.skill": 2,
  "codex.skill-content": 1,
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
  defaultVisibility?: Record<string, boolean>;
  limit?: number;
  onOpenCardSettings?: () => void;
  onReset?: () => void;
  visibility?: ConversationContentVisibility;
}

async function renderPopover({
  defaultVisibility = {},
  limit = 2,
  onOpenCardSettings,
  onReset = vi.fn(),
  visibility = allPrimaryVisible,
}: RenderOptions = {}) {
  listAdapters.mockResolvedValue(primaryAdapters);
  const onChange = vi.fn<(type: string, checked: boolean) => void>();
  const tree = (
    <ConversationCardKindRegistryProvider>
      <ConversationContentFilterPopover
        colors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        contentCardOrder={[]}
        contentCardToolbarLimit={limit}
        contentTypeCounts={primaryCounts}
        defaultVisibility={defaultVisibility}
        onChange={onChange}
        onOpenCardSettings={onOpenCardSettings}
        onReset={onReset}
        t={t}
        visibility={visibility}
      />
    </ConversationCardKindRegistryProvider>
  );
  const view = render(tree);
  await act(async () => undefined);
  return {
    onChange,
    onOpenCardSettings,
    onReset,
    rerender: async (next: RenderOptions) => {
      view.rerender(
        <ConversationCardKindRegistryProvider>
          <ConversationContentFilterPopover
            colors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
            contentCardOrder={[]}
            contentCardToolbarLimit={next.limit ?? limit}
            contentTypeCounts={primaryCounts}
            defaultVisibility={next.defaultVisibility ?? defaultVisibility}
            onChange={onChange}
            onOpenCardSettings={next.onOpenCardSettings ?? onOpenCardSettings}
            onReset={next.onReset ?? onReset}
            t={t}
            visibility={next.visibility ?? visibility}
          />
        </ConversationCardKindRegistryProvider>,
      );
      await act(async () => undefined);
    },
  };
}

async function renderManyPopover() {
  listAdapters.mockResolvedValue(manyAdapters);
  const onChange = vi.fn();
  render(
    <ConversationCardKindRegistryProvider>
      <ConversationContentFilterPopover
        colors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        contentCardOrder={[]}
        contentCardToolbarLimit={4}
        contentTypeCounts={manyCounts}
        defaultVisibility={{}}
        onChange={onChange}
        onReset={vi.fn()}
        t={t}
        visibility={{
          answer: true,
          command: true,
          "file-change": true,
          mcp: true,
          plan: true,
          skill: true,
          tool: true,
        }}
      />
    </ConversationCardKindRegistryProvider>,
  );
  await act(async () => undefined);
}

function rowLabels(): string[] {
  return screen
    .getAllByRole("listitem")
    .map((row) => row.getAttribute("aria-label") ?? "");
}

function triggerButton(name: RegExp | string = /^筛选/) {
  return screen.getByRole("button", { name });
}

function openPopover() {
  fireEvent.click(triggerButton());
  return screen.getByRole("dialog", { name: "内容卡片筛选" });
}

describe("ConversationContentFilterPopover trigger", () => {
  it("shows a neutral trigger when all types are visible", async () => {
    await renderPopover();
    const trigger = triggerButton("筛选");
    expect(trigger.getAttribute("data-filter-state")).toBe("neutral");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(trigger.textContent).not.toContain("/");
    expect(
      trigger.querySelector("[data-content-filter-folded-dot]"),
    ).toBeNull();
  });

  it("switches to an active summary when an inline type is hidden without the folded dot", async () => {
    await renderPopover({
      visibility: { ...allPrimaryVisible, "file-change": false },
    });
    const trigger = triggerButton("筛选 4/5");
    expect(trigger.getAttribute("data-filter-state")).toBe("active");
    expect(
      trigger.querySelector("[data-content-filter-folded-dot]"),
    ).toBeNull();
  });

  it("adds a folded-hidden status dot and tooltip when a folded type is hidden", async () => {
    await renderPopover({
      visibility: { ...allPrimaryVisible, tool: false },
    });
    const trigger = triggerButton("筛选 4/5");
    expect(trigger.getAttribute("data-filter-state")).toBe("active");
    expect(
      trigger.querySelector("[data-content-filter-folded-dot]"),
    ).not.toBeNull();

    fireEvent.pointerMove(trigger, { pointerType: "mouse" });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(screen.getByRole("tooltip").textContent).toContain(
      "折叠区已隐藏 1 类：Tool",
    );
  });
});

describe("ConversationContentFilterPopover open/close", () => {
  it("toggles on click, closes on outside click and Escape, and stays non-modal", async () => {
    await renderPopover();

    const dialog = openPopover();
    expect(dialog.getAttribute("aria-modal")).toBeNull();
    expect(dialog.className).toContain("rounded-2xl");
    expect(dialog.className).toContain("backdrop-blur-xl");
    expect(triggerButton().getAttribute("aria-expanded")).toBe("true");

    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(triggerButton().getAttribute("aria-expanded")).toBe("false");

    openPopover();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();

    openPopover();
    fireEvent.click(triggerButton());
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("ignores internal list scrolls and repositions when filtered rows change", async () => {
    await renderManyPopover();
    const trigger = triggerButton();
    const rectSpy = vi.spyOn(trigger, "getBoundingClientRect");

    openPopover();
    const callsAfterOpen = rectSpy.mock.calls.length;

    const list = screen.getByRole("list", { name: "当前可用的内容卡片类型" });
    fireEvent.scroll(list);
    expect(rectSpy).toHaveBeenCalledTimes(callsAfterOpen);

    const searchInput = screen.getByRole("searchbox", {
      name: "按名称或作用域搜索卡片类型",
    });
    fireEvent.change(searchInput, { target: { value: "MCP" } });
    expect(rectSpy.mock.calls.length).toBeGreaterThan(callsAfterOpen);
  });
});

describe("ConversationContentFilterPopover content", () => {
  it("lists every available type in global order with checks, badges, counts and folded separator", async () => {
    await renderPopover({
      defaultVisibility: { "file-change": false },
      limit: 2,
      visibility: { ...allPrimaryVisible, "file-change": false },
    });
    openPopover();

    expect(screen.getByText("4/5 显示中")).toBeTruthy();
    expect(rowLabels()).toEqual([
      "回答文字",
      "文件更改",
      "Tool",
      "Antigravity · MCP",
      "Codex · Skill",
    ]);

    const answerRow = screen.getByRole("listitem", { name: "回答文字" });
    const answerCheckbox = screen.getByRole("checkbox", {
      name: "显示或隐藏回答文字（2 张卡片）",
    });
    expect(answerCheckbox.getAttribute("aria-checked")).toBe("true");
    expect(answerRow.textContent).toContain("2");
    expect(answerRow.querySelector("svg")).not.toBeNull();

    const fileChangeRow = screen.getByRole("listitem", { name: "文件更改" });
    expect(
      screen
        .getByRole("checkbox", { name: "显示或隐藏文件更改（3 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    expect(fileChangeRow.textContent).toContain("默认隐藏");

    const skillRow = screen.getByRole("listitem", { name: "Codex · Skill" });
    expect(skillRow.textContent).toContain("宿主专属");
    expect(skillRow.textContent).toContain("2");

    const rows = screen.getAllByRole("listitem");
    const separator = screen.getByRole("separator", {
      name: "折叠区 · 工具条仅外显前 2 项",
    });
    expect(
      rows[1]?.compareDocumentPosition(separator) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      separator.compareDocumentPosition(rows[2]!) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("omits the folded separator when the limit covers all types or is zero", async () => {
    const { rerender } = await renderPopover({ limit: 2 });
    openPopover();
    expect(screen.queryByRole("separator")).not.toBeNull();

    await rerender({ limit: 5 });
    expect(screen.queryByRole("separator")).toBeNull();

    await rerender({ limit: 0 });
    expect(screen.queryByRole("separator")).toBeNull();
  });

  it("shows keyword search only above six types and filters by label and scope keyword", async () => {
    await renderPopover();
    openPopover();
    expect(screen.queryByRole("searchbox")).toBeNull();
    cleanup();

    await renderManyPopover();
    openPopover();
    expect(rowLabels()).toHaveLength(7);
    const search = screen.getByRole("searchbox", {
      name: "按名称或作用域搜索卡片类型",
    });

    fireEvent.change(search, { target: { value: "文件" } });
    expect(rowLabels()).toEqual(["文件更改"]);

    fireEvent.change(search, { target: { value: "scoped" } });
    expect(rowLabels()).toEqual([
      "Antigravity · 命令",
      "Antigravity · MCP",
      "Codex · 计划",
      "Codex · Skill",
    ]);

    fireEvent.change(search, { target: { value: "codex" } });
    expect(rowLabels()).toEqual([
      "文件更改",
      "Tool",
      "Codex · 计划",
      "Codex · Skill",
    ]);

    fireEvent.change(search, { target: { value: "codex 宿主专属" } });
    expect(rowLabels()).toEqual(["Codex · 计划", "Codex · Skill"]);

    fireEvent.change(search, { target: { value: "没有这种类型" } });
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
    expect(screen.getByText("没有匹配的卡片类型")).toBeTruthy();
  });

  it("reads and writes aggregate group keys so the state survives a host switch", async () => {
    listAdapters.mockResolvedValue(primaryAdapters);
    const onChange = vi.fn();
    const tree = (
      counts: Record<string, number>,
      visibility: Record<string, boolean> = { "file-change": false },
    ) => (
      <ConversationCardKindRegistryProvider>
        <ConversationContentFilterPopover
          colors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          contentCardOrder={[]}
          contentCardToolbarLimit={4}
          contentTypeCounts={counts}
          defaultVisibility={{}}
          onChange={onChange}
          onReset={vi.fn()}
          t={t}
          visibility={visibility}
        />
      </ConversationCardKindRegistryProvider>
    );
    const view = render(
      tree({
        answer: 1,
        "antigravity.file-change": 1,
        "antigravity.mcp": 1,
      }),
    );
    await act(async () => undefined);
    openPopover();

    expect(
      screen
        .getByRole("checkbox", { name: "显示或隐藏文件更改（1 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    expect(
      screen.getByRole("checkbox", {
        name: "显示或隐藏Antigravity · MCP（1 张卡片）",
      }),
    ).toBeTruthy();

    // Same aggregate row, different host: the off state is re-read, not reset.
    view.rerender(
      tree({
        answer: 1,
        "codex.file-change": 1,
        "codex.skill": 1,
      }),
    );
    await act(async () => undefined);
    expect(
      screen
        .getByRole("checkbox", { name: "显示或隐藏文件更改（1 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    expect(
      screen.getByRole("checkbox", {
        name: "显示或隐藏Codex · Skill（1 张卡片）",
      }),
    ).toBeTruthy();

    // A legacy host-prefixed key no longer controls the aggregated row.
    view.rerender(
      tree(
        {
          answer: 1,
          "codex.file-change": 1,
        },
        { "codex.file-change": false },
      ),
    );
    await act(async () => undefined);
    const aggregateCheckbox = screen.getByRole("checkbox", {
      name: "显示或隐藏文件更改（1 张卡片）",
    });
    expect(aggregateCheckbox.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(aggregateCheckbox);
    expect(onChange).toHaveBeenCalledWith("file-change", false);
  });

  it("keeps live visibility updates while the popover stays open", async () => {
    const { rerender } = await renderPopover();
    openPopover();

    await rerender({
      visibility: { ...allPrimaryVisible, tool: false },
    });

    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(
      screen
        .getByRole("checkbox", { name: "显示或隐藏Tool（3 张卡片）" })
        .getAttribute("aria-checked"),
    ).toBe("false");
    expect(triggerButton("筛选 4/5")).toBeTruthy();
  });
});

describe("ConversationContentFilterPopover actions", () => {
  it("runs select all, answer only, invert and restore defaults on effective visibility", async () => {
    const { onChange, onReset } = await renderPopover({
      visibility: {
        answer: true,
        "file-change": false,
        mcp: true,
        skill: true,
        tool: false,
      },
    });
    openPopover();

    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    expect(onChange.mock.calls).toEqual([
      ["file-change", true],
      ["tool", true],
    ]);

    onChange.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "仅看回答" }));
    expect(onChange.mock.calls).toEqual([
      ["mcp", false],
      ["skill", false],
    ]);

    onChange.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "反选" }));
    expect(onChange.mock.calls).toEqual([
      ["answer", false],
      ["file-change", true],
      ["tool", true],
      ["mcp", false],
      ["skill", false],
    ]);

    onChange.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "恢复默认" }));
    expect(onReset).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("isolates a single type from its row", async () => {
    const { onChange } = await renderPopover();
    openPopover();

    fireEvent.click(screen.getByRole("button", { name: "仅看文件更改" }));
    expect(onChange.mock.calls).toEqual([
      ["answer", false],
      ["tool", false],
      ["mcp", false],
      ["skill", false],
    ]);
  });

  it("invokes the footer settings shortcut and closes the popover", async () => {
    const onOpenCardSettings = vi.fn();
    await renderPopover({ onOpenCardSettings });
    openPopover();

    fireEvent.click(
      screen.getByRole("button", { name: "管理排序与默认显示…" }),
    );
    expect(onOpenCardSettings).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("ConversationDetailToolbar filter integration", () => {
  it("keeps hidden folded types out of the Top-N chips and wires reset and settings shortcuts", async () => {
    listAdapters.mockResolvedValue(primaryAdapters);
    const onResetContentVisibility = vi.fn();
    const onOpenContentCardSettings = vi.fn();
    render(
      <ConversationCardKindRegistryProvider>
        <ConversationDetailToolbar
          backLabel="返回"
          backText="返回"
          contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
          contentCardDefaultVisibility={{}}
          contentCardOrder={[]}
          contentCardToolbarLimit={2}
          contentTypeCounts={primaryCounts}
          contentVisibility={{ ...allPrimaryVisible, tool: false }}
          onBack={vi.fn()}
          onContentVisibilityChange={vi.fn()}
          onExport={vi.fn()}
          onOpenContentCardSettings={onOpenContentCardSettings}
          onResetContentVisibility={onResetContentVisibility}
          onReturnToBrowser={vi.fn()}
          showBrowserShortcut={false}
          t={t}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    expect(screen.getAllByRole("switch")).toHaveLength(2);
    expect(screen.queryByRole("switch", { name: /Tool/ })).toBeNull();
    const trigger = screen.getByRole("button", { name: "筛选 4/5" });
    expect(
      trigger.querySelector("[data-content-filter-folded-dot]"),
    ).not.toBeNull();

    fireEvent.click(trigger);
    expect(screen.getByRole("dialog", { name: "内容卡片筛选" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "恢复默认" }));
    expect(onResetContentVisibility).toHaveBeenCalledTimes(1);

    fireEvent.click(
      screen.getByRole("button", { name: "管理排序与默认显示…" }),
    );
    expect(onOpenContentCardSettings).toHaveBeenCalledTimes(1);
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
