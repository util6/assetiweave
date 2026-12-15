/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { messages } from "../../i18n/messages";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
} from "../../types";
import { ConversationCardKindRegistryProvider } from "../conversations/ConversationCardKindRegistry";
import {
  ConversationContentCardSettings,
  type ConversationContentCardSettingsValue,
} from "./ConversationContentCardSettings";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

const dndState = vi.hoisted(() => ({
  onDragEnd: null as ((event: unknown) => void) | null,
}));
vi.mock("@dnd-kit/core", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@dnd-kit/core")>();
  const React = await import("react");
  return {
    ...actual,
    DndContext: (props: Record<string, unknown>) => {
      dndState.onDragEnd = props.onDragEnd as (event: unknown) => void;
      return React.createElement(
        actual.DndContext,
        props as Parameters<typeof actual.DndContext>[0],
      );
    },
  };
});

const t: Translator = (key) => messages.zh[key] ?? key;

function cardKind(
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

const claudeCode = {
  id: "claude-code",
  name: "Claude Code",
  card_kinds: [
    cardKind("claude-code.reasoning", "reasoning", "Reasoning"),
    cardKind("claude-code.file-change", "file-change", "File change", "diff"),
  ],
};
const codex = {
  id: "codex",
  name: "Codex",
  card_kinds: [
    cardKind("codex.reasoning", "reasoning", "Reasoning"),
    cardKind("codex.file-change", "file-change", "File change", "diff"),
  ],
};
const antigravity = {
  id: "antigravity",
  name: "Antigravity",
  card_kinds: [cardKind("antigravity.mcp", "mcp", "MCP", "json")],
};

const answerLabel = messages.zh["conversation.content.answer"];
const sharedLabel = messages.zh["settings.conversation.contentCardScopeShared"];
const scopedLabel = messages.zh["settings.conversation.contentCardScopeScoped"];
const skeletonLabel =
  messages.zh["settings.conversation.contentCardScopeAnswer"];

function baseValue(
  overrides: Partial<ConversationContentCardSettingsValue> = {},
): ConversationContentCardSettingsValue {
  return {
    contentCardColors: {},
    contentCardDefaultVisibility: {},
    contentCardOrder: [],
    contentCardToolbarLimit: 4,
    ...overrides,
  };
}

async function renderControl(initial: ConversationContentCardSettingsValue) {
  const onChange = vi.fn();
  const tree = (value: ConversationContentCardSettingsValue) => (
    <ConversationCardKindRegistryProvider>
      <ConversationContentCardSettings
        onChange={onChange}
        t={t}
        value={value}
      />
    </ConversationCardKindRegistryProvider>
  );
  const view = render(tree(initial));
  await act(async () => undefined);
  return {
    onChange,
    rerender: async (next: ConversationContentCardSettingsValue) => {
      view.rerender(tree(next));
      await act(async () => undefined);
    },
  };
}

function rowNames() {
  return screen
    .getAllByRole("listitem")
    .map((row) => row.getAttribute("aria-label"));
}

function moveUpButton(label: string) {
  return screen.getByRole("button", {
    name: messages.zh["settings.conversation.contentCardMoveUpFor"].replace(
      "{{label}}",
      label,
    ),
  });
}

function moveDownButton(label: string) {
  return screen.getByRole("button", {
    name: messages.zh["settings.conversation.contentCardMoveDownFor"].replace(
      "{{label}}",
      label,
    ),
  });
}

function moveTopButton(label: string) {
  return screen.getByRole("button", {
    name: messages.zh["settings.conversation.contentCardMoveTopFor"].replace(
      "{{label}}",
      label,
    ),
  });
}

function defaultShowSwitch(label: string) {
  return screen.getByRole("switch", {
    name: messages.zh[
      "settings.conversation.contentCardDefaultShowFor"
    ].replace("{{label}}", label),
  });
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  dndState.onDragEnd = null;
});

describe("ConversationContentCardSettings", () => {
  it("renders the Answer skeleton and aggregated scope rows in default order with scope badges", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    await renderControl(baseValue());

    expect(rowNames()).toEqual([
      answerLabel,
      "File change",
      "Reasoning",
      "Antigravity · MCP",
    ]);
    expect(screen.getAllByText(answerLabel).length).toBeGreaterThan(0);
    expect(
      screen.getAllByText(
        messages.zh["settings.conversation.contentCardScopeAnswer"],
      ),
    ).toHaveLength(1);
    expect(screen.getAllByText(sharedLabel)).toHaveLength(2);
    expect(screen.getAllByText(scopedLabel)).toHaveLength(1);
    expect(screen.getAllByRole("textbox", { name: "Reasoning" })).toHaveLength(
      1,
    );
    expect(
      screen.getAllByRole("textbox", { name: "File change" }),
    ).toHaveLength(1);
    expect(
      screen.getByRole("textbox", { name: "Antigravity · MCP" }),
    ).toBeTruthy();
    expect(screen.getByText(skeletonLabel)).toBeTruthy();
  });

  it("saves toolbar limit changes and moves the splitter after the Nth row", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({ contentCardToolbarLimit: 2 });
    const { onChange, rerender } = await renderControl(initial);

    expect(screen.getByRole("separator").textContent).toContain(
      messages.zh["settings.conversation.contentCardSplitter"].replace(
        "{{count}}",
        "2",
      ),
    );
    const slider = screen.getByRole("slider", {
      name: messages.zh["settings.conversation.contentCardToolbarLimit"],
    }) as HTMLInputElement;
    expect(slider.value).toBe("2");

    fireEvent.change(slider, { target: { value: "1" } });
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith({
      ...initial,
      contentCardToolbarLimit: 1,
    });

    await rerender({ ...initial, contentCardToolbarLimit: 1 });
    const separator = screen.getByRole("separator");
    const separatorLabel = messages.zh[
      "settings.conversation.contentCardSplitter"
    ].replace("{{count}}", "1");
    expect(separator.textContent).toContain(separatorLabel);
    const rows = screen.getAllByRole("listitem");
    expect(
      rows[0].compareDocumentPosition(separator) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      separator.compareDocumentPosition(rows[1]) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    await rerender({ ...initial, contentCardToolbarLimit: 3 });
    const thirdSeparator = screen.getByRole("separator");
    expect(thirdSeparator.textContent).toContain(
      messages.zh["settings.conversation.contentCardSplitter"].replace(
        "{{count}}",
        "3",
      ),
    );
    const orderedRows = screen.getAllByRole("listitem");
    expect(
      orderedRows[2].compareDocumentPosition(thirdSeparator) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      thirdSeparator.compareDocumentPosition(orderedRows[3]) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("hides the splitter when the limit covers every registered card type", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    await renderControl(baseValue({ contentCardToolbarLimit: 8 }));

    expect(screen.queryByRole("separator")).toBeNull();
  });

  it("shows the folded-into-filter hint and no splitter when the limit is 0", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    await renderControl(baseValue({ contentCardToolbarLimit: 0 }));

    expect(screen.queryByRole("separator")).toBeNull();
    expect(
      screen.getByText(
        messages.zh["settings.conversation.contentCardToolbarLimitZeroHint"],
      ),
    ).toBeTruthy();
  });

  const customOrder = ["reasoning", "file_change", "legacy-app.trace"];

  it("moves rows with accessible up, down, and top controls while preserving legacy keys", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({ contentCardOrder: customOrder });
    const { onChange } = await renderControl(initial);
    expect(rowNames()).toEqual([
      "Reasoning",
      "File change",
      answerLabel,
      "Antigravity · MCP",
    ]);

    fireEvent.click(moveDownButton(answerLabel));
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardOrder: [
        "reasoning",
        "file-change",
        "mcp",
        "answer",
        "legacy-app.trace",
      ],
    });

    fireEvent.click(moveUpButton("File change"));
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardOrder: [
        "file-change",
        "reasoning",
        "answer",
        "mcp",
        "legacy-app.trace",
      ],
    });

    fireEvent.click(moveTopButton("Antigravity · MCP"));
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardOrder: [
        "mcp",
        "reasoning",
        "file-change",
        "answer",
        "legacy-app.trace",
      ],
    });
    expect((moveUpButton("Reasoning") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect((moveTopButton("Reasoning") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(
      (moveDownButton("Antigravity · MCP") as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("writes drag reordering through the same normalized merge", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({ contentCardOrder: customOrder });
    const { onChange } = await renderControl(initial);

    expect(dndState.onDragEnd).toBeTruthy();
    await act(async () => {
      dndState.onDragEnd?.({
        active: { id: "reasoning" },
        over: { id: "file-change" },
      });
    });

    expect(onChange).toHaveBeenCalledWith({
      ...initial,
      contentCardOrder: [
        "file-change",
        "reasoning",
        "answer",
        "mcp",
        "legacy-app.trace",
      ],
    });
  });

  it("restores the default order without touching colors, default visibility, or legacy keys", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({
      contentCardColors: { reasoning: "#123456" },
      contentCardDefaultVisibility: { answer: false },
      contentCardOrder: customOrder,
      contentCardToolbarLimit: 2,
    });
    const { onChange } = await renderControl(initial);

    fireEvent.click(
      screen.getByRole("button", {
        name: messages.zh[
          "settings.conversation.contentCardRestoreDefaultOrder"
        ],
      }),
    );

    expect(onChange).toHaveBeenCalledWith({
      ...initial,
      contentCardOrder: [
        "answer",
        "file-change",
        "reasoning",
        "mcp",
        "legacy-app.trace",
      ],
    });
  });

  it("keeps Answer first when a previously preserved legacy key is re-registered after restoring default order", async () => {
    const legacyTrace = {
      id: "legacy-app",
      name: "Legacy App",
      card_kinds: [cardKind("legacy-app.trace", "legacy-app.trace", "Trace")],
    };
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({ contentCardOrder: customOrder });
    const { onChange } = await renderControl(initial);

    fireEvent.click(
      screen.getByRole("button", {
        name: messages.zh[
          "settings.conversation.contentCardRestoreDefaultOrder"
        ],
      }),
    );
    const restoredOrder = (
      onChange.mock.calls[0]?.[0] as ConversationContentCardSettingsValue
    ).contentCardOrder;

    cleanup();
    listAdapters.mockResolvedValue([
      claudeCode,
      codex,
      antigravity,
      legacyTrace,
    ]);
    await renderControl(baseValue({ contentCardOrder: restoredOrder }));

    const labels = screen
      .getAllByRole("listitem")
      .map((item) => item.getAttribute("aria-label"));
    expect(labels[0]).toBe(answerLabel);
    expect(labels).toContain("Legacy App · Trace");
  });

  it("clears contentCardOrder to the default when only registered keys were customized", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex]);
    const initial = baseValue({
      contentCardColors: { reasoning: "#123456" },
      contentCardOrder: ["reasoning", "answer"],
    });
    const { onChange } = await renderControl(initial);

    fireEvent.click(
      screen.getByRole("button", {
        name: messages.zh[
          "settings.conversation.contentCardRestoreDefaultOrder"
        ],
      }),
    );

    expect(onChange).toHaveBeenCalledWith({
      ...initial,
      contentCardOrder: [],
    });
  });

  it("reads default visibility through legacy/member key inheritance and writes aggregate keys", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({
      contentCardDefaultVisibility: {
        "claude-code.reasoning": false,
        "claude-code.file-change": true,
      },
    });
    const { onChange } = await renderControl(initial);

    const answerSwitch = defaultShowSwitch(answerLabel);
    expect(answerSwitch.getAttribute("aria-checked")).toBe("true");
    expect(defaultShowSwitch("Reasoning").getAttribute("aria-checked")).toBe(
      "false",
    );
    expect(defaultShowSwitch("File change").getAttribute("aria-checked")).toBe(
      "true",
    );
    expect(
      defaultShowSwitch("Antigravity · MCP").getAttribute("aria-checked"),
    ).toBe("true");

    fireEvent.click(answerSwitch);
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardDefaultVisibility: {
        "claude-code.reasoning": false,
        "claude-code.file-change": true,
        answer: false,
      },
    });

    fireEvent.click(defaultShowSwitch("Reasoning"));
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardDefaultVisibility: {
        "claude-code.reasoning": false,
        "claude-code.file-change": true,
        reasoning: true,
      },
    });

    fireEvent.click(defaultShowSwitch("Antigravity · MCP"));
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardDefaultVisibility: {
        "claude-code.reasoning": false,
        "claude-code.file-change": true,
        mcp: false,
      },
    });
  });

  it("edits shared, scoped, and answer colors by aggregate key and keeps historical keys", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({
      contentCardColors: {
        "claude-code.reasoning": "#123456",
        file_change: "#13579b",
        answer: "#b99545",
        "legacy-app.trace": "#010203",
      },
    });
    const { onChange } = await renderControl(initial);

    const reasoning = screen.getByRole("textbox", {
      name: "Reasoning",
    }) as HTMLInputElement;
    expect(reasoning.value).toBe("#123456");
    expect(
      (screen.getByRole("textbox", { name: "File change" }) as HTMLInputElement)
        .value,
    ).toBe("#13579b");
    expect(
      (screen.getByRole("textbox", { name: answerLabel }) as HTMLInputElement)
        .value,
    ).toBe("#b99545");
    expect(
      (screen.getByRole("textbox", { name: "Trace" }) as HTMLInputElement)
        .value,
    ).toBe("#010203");

    fireEvent.change(reasoning, { target: { value: "#abcdef" } });
    fireEvent.blur(reasoning);
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardColors: {
        ...initial.contentCardColors,
        reasoning: "#abcdef",
      },
    });

    const mcpColor = screen.getByLabelText("Antigravity · MCP", {
      selector: 'input[type="color"]',
    }) as HTMLInputElement;
    fireEvent.change(mcpColor, { target: { value: "#654321" } });
    expect(onChange).toHaveBeenLastCalledWith({
      ...initial,
      contentCardColors: {
        ...initial.contentCardColors,
        mcp: "#654321",
      },
    });
  });

  it("keeps ungrouped historical color keys editable and lets users add a new one", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const initial = baseValue({
      contentCardColors: { "legacy-app.trace": "#010203" },
    });
    const { onChange } = await renderControl(initial);

    expect(
      screen.getByText(
        messages.zh["settings.conversation.contentCardColorsHistorical"],
      ),
    ).toBeTruthy();
    expect(screen.getByRole("textbox", { name: "Trace" })).toBeTruthy();

    const draft = screen.getByRole("textbox", {
      name: messages.zh["settings.conversation.addCardKind"],
    });
    fireEvent.change(draft, { target: { value: "custom-app.trace" } });
    fireEvent.click(
      screen.getByRole("button", {
        name: messages.zh["settings.conversation.addCardKind"],
      }),
    );

    expect(onChange).toHaveBeenCalledWith({
      ...initial,
      contentCardColors: {
        "legacy-app.trace": "#010203",
        "custom-app.trace": expect.stringMatching(/^#[0-9a-f]{6}$/),
      },
    });
  });
});
