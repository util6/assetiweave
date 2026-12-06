/* @vitest-environment jsdom */

import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
  ConversationContentVisibility,
} from "../../types";
import {
  ConversationCardKindRegistryProvider,
  buildConversationCardRegistry,
  type ConversationCardKindAdapterSource,
} from "./ConversationCardKindRegistry";
import { ConversationExportDialog } from "./ConversationExportDialog";
import {
  ConversationContentFilter,
  conversationContentFilterOptions,
} from "./ConversationToolbarControls";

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

function optionKeys(availableTypes: readonly string[]) {
  return conversationContentFilterOptions({
    answerLabel: "回答文字",
    availableTypes,
    groups,
    t,
  }).map((option) => option.key);
}

describe("content filter options", () => {
  it("puts the Answer skeleton first, shared groups next and host-scoped groups last", () => {
    const options = conversationContentFilterOptions({
      answerLabel: "回答文字",
      availableTypes: ["answer", "tool", "file-change", "mcp", "skill"],
      groups,
      t,
    });

    expect(options.map((option) => option.key)).toEqual([
      "answer",
      "file-change",
      "tool",
      "mcp",
      "skill",
    ]);
    expect(options.map((option) => option.label)).toEqual([
      "回答文字",
      "文件更改",
      "Tool",
      "Antigravity · MCP",
      "Codex · Skill",
    ]);
    expect(options.map((option) => option.group?.kind ?? "skeleton")).toEqual([
      "skeleton",
      "shared",
      "shared",
      "scoped",
      "scoped",
    ]);
  });

  it("resolves host-prefixed scope ids onto the aggregate key without duplicating rows", () => {
    expect(
      optionKeys(["answer", "codex.tool", "antigravity.file-change"]),
    ).toEqual(["answer", "file-change", "tool"]);
    expect(optionKeys(["skill", "codex.skill", "codex.skill-content"])).toEqual(
      ["skill"],
    );
  });

  it("keeps one row per aggregate key even when the scope mixes hosts", () => {
    const keys = optionKeys([
      "answer",
      "antigravity.file-change",
      "codex.file-change",
      "file_change",
      "mcp",
      "codex.mcp",
    ]);

    expect(keys).toEqual(["answer", "file-change", "mcp"]);
    expect(new Set(keys).size).toBe(keys.length);
  });
});

describe("ConversationContentFilter", () => {
  it("reads and writes aggregate group keys so the state survives a host switch", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const onChange = vi.fn();

    function Harness({
      types,
      visibility,
    }: {
      types: readonly string[];
      visibility: ConversationContentVisibility;
    }) {
      return (
        <ConversationCardKindRegistryProvider>
          <ConversationContentFilter
            availableTypes={types}
            onChange={onChange}
            t={t}
            visibility={visibility}
          />
        </ConversationCardKindRegistryProvider>
      );
    }

    const { rerender } = render(
      <Harness
        types={["answer", "antigravity.file-change", "antigravity.mcp"]}
        visibility={{ "file-change": false }}
      />,
    );
    await act(async () => undefined);

    const antigravityToggle = screen.getByRole("switch", {
      name: "显示或隐藏文件更改",
    });
    expect(antigravityToggle.getAttribute("aria-checked")).toBe("false");
    expect(
      document.querySelectorAll("[data-content-filter-key]"),
    ).toHaveLength(3);
    expect(screen.getByText("Antigravity · MCP")).toBeTruthy();

    // Same aggregate row, different host: the off state is re-read, not reset.
    rerender(
      <Harness
        types={["answer", "codex.file-change", "codex.skill"]}
        visibility={{ "file-change": false }}
      />,
    );
    const codexToggle = screen.getByRole("switch", {
      name: "显示或隐藏文件更改",
    });
    expect(codexToggle.getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText("Codex · Skill")).toBeTruthy();

    // A legacy host-prefixed key no longer controls the aggregated row.
    rerender(
      <Harness
        types={["answer", "codex.file-change"]}
        visibility={{ "codex.file-change": false }}
      />,
    );
    const aggregateToggle = screen.getByRole("switch", {
      name: "显示或隐藏文件更改",
    });
    expect(aggregateToggle.getAttribute("aria-checked")).toBe("true");

    act(() => {
      aggregateToggle.click();
    });
    expect(onChange).toHaveBeenCalledWith("file-change", false);
  });
});

describe("ConversationExportDialog content filter parity", () => {
  it("lists the same aggregate rows as the detail toolbar", async () => {
    listAdapters.mockResolvedValue([antigravity, codex]);
    const availableTypes = ["answer", "file-change", "tool", "mcp", "skill"];
    const visibility: ConversationContentVisibility = {
      answer: true,
      "file-change": false,
      mcp: true,
      skill: false,
      tool: true,
    };

    const { container } = render(
      <>
        <ConversationCardKindRegistryProvider>
          <ConversationContentFilter
            availableTypes={availableTypes}
            onChange={vi.fn()}
            t={t}
            visibility={visibility}
          />
          <ConversationExportDialog
            availableTypes={availableTypes}
            contentCardColors={{}}
            exporting={false}
            mode="session"
            onClose={vi.fn()}
            onConfirm={async () => undefined}
            onOutputRootChange={vi.fn()}
            onPickOutputRoot={async () => null}
            onVisibilityChange={vi.fn()}
            outputRoot="/tmp/conversation-export"
            turnCount={2}
            t={t}
            visibility={visibility}
          />
        </ConversationCardKindRegistryProvider>
      </>,
    );
    await act(async () => undefined);

    const keysOf = (root: ParentNode) =>
      [...root.querySelectorAll("[data-content-filter-key]")].map((node) =>
        node.getAttribute("data-content-filter-key"),
      );

    const toolbarKeys = keysOf(container);
    const dialogKeys = keysOf(document.body).slice(toolbarKeys.length);

    expect(toolbarKeys).toEqual([
      "answer",
      "file-change",
      "tool",
      "mcp",
      "skill",
    ]);
    expect(dialogKeys).toEqual(toolbarKeys);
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
