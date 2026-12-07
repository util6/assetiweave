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
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
} from "../../types";
import { ConversationCardKindRegistryProvider } from "../conversations/ConversationCardKindRegistry";
import { ConversationContentCardColorControl } from "./ConversationContentCardColors";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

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

async function renderControl(value: ConversationContentCardColorSettings) {
  const onChange = vi.fn();
  render(
    <ConversationCardKindRegistryProvider>
      <ConversationContentCardColorControl
        onChange={onChange}
        t={t}
        value={value}
      />
    </ConversationCardKindRegistryProvider>,
  );
  await act(async () => undefined);
  return onChange;
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("ConversationContentCardColorControl", () => {
  it("collapses multi-host card kinds into one shared field per semantic key", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    await renderControl({});

    expect(
      screen.getByText(
        messages.zh["settings.conversation.contentCardColorsShared"],
      ),
    ).toBeTruthy();
    expect(screen.getAllByRole("textbox", { name: "Reasoning" })).toHaveLength(
      1,
    );
    expect(
      screen.getAllByRole("textbox", { name: "File change" }),
    ).toHaveLength(1);
    expect(
      screen.getByRole("textbox", { name: "Antigravity · MCP" }),
    ).toBeTruthy();
    expect(
      screen.getByText(
        messages.zh["settings.conversation.contentCardColorsScoped"],
      ),
    ).toBeTruthy();
  });

  it("hides the host-only section when every declared kind is shared", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex]);
    await renderControl({});

    expect(
      screen.queryByText(
        messages.zh["settings.conversation.contentCardColorsScoped"],
      ),
    ).toBeNull();
  });

  it("shows a stored legacy host key as the aggregate initial color and writes the aggregate key", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex, antigravity]);
    const onChange = await renderControl({
      "claude-code.reasoning": "#123456",
    });

    const reasoning = screen.getAllByRole("textbox", { name: "Reasoning" });
    expect(reasoning).toHaveLength(1);
    expect((reasoning[0] as HTMLInputElement).value).toBe("#123456");

    fireEvent.change(reasoning[0], { target: { value: "#abcdef" } });
    fireEvent.blur(reasoning[0]);

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith({
      "claude-code.reasoning": "#123456",
      reasoning: "#abcdef",
    });
  });

  it("keeps ungrouped historical keys editable and lets users add a new one", async () => {
    listAdapters.mockResolvedValue([]);
    const onChange = await renderControl({ "legacy-app.trace": "#010203" });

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
      "legacy-app.trace": "#010203",
      "custom-app.trace": expect.stringMatching(/^#[0-9a-f]{6}$/),
    });
  });

  it("renders the fixed Answer skeleton separately and keeps stored answer colors out of historical keys", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex]);
    const onChange = await renderControl({ answer: "#b99545" });

    expect(
      screen.getByText(
        messages.zh["settings.conversation.contentCardColorsSkeleton"],
      ),
    ).toBeTruthy();
    expect(
      screen.queryByText(
        messages.zh["settings.conversation.contentCardColorsHistorical"],
      ),
    ).toBeNull();

    const answerInput = screen.getByRole("textbox", {
      name: messages.zh["conversation.content.answer"],
    }) as HTMLInputElement;
    expect(answerInput.value).toBe("#b99545");

    fireEvent.change(answerInput, { target: { value: "#c0ffee" } });
    fireEvent.blur(answerInput);

    expect(onChange).toHaveBeenCalledWith({ answer: "#c0ffee" });
  });

  it("inherits legacy underscore keys onto shared aggregate rows without duplicating historical rows", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex]);
    await renderControl({
      file_change: "#13579b",
      "codex.reasoning": "#2468ac",
    });

    expect(
      screen.queryByText(
        messages.zh["settings.conversation.contentCardColorsHistorical"],
      ),
    ).toBeNull();
    const fileChangeInput = screen.getByRole("textbox", {
      name: "File change",
    }) as HTMLInputElement;
    expect(fileChangeInput.value).toBe("#13579b");
  });

  it("decouples native color picker inputs from the hex textbox label and commits color input edits", async () => {
    listAdapters.mockResolvedValue([claudeCode, codex]);
    const onChange = vi.fn();
    const initialColors = { answer: "#b99545" };
    const { container } = render(
      <ConversationCardKindRegistryProvider>
        <ConversationContentCardColorControl
          onChange={onChange}
          t={t}
          value={initialColors}
        />
      </ConversationCardKindRegistryProvider>,
    );
    await act(async () => undefined);

    const colorInputs = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="color"]'),
    );
    expect(colorInputs.length).toBeGreaterThanOrEqual(2);
    for (const colorInput of colorInputs) {
      expect(colorInput.closest("label")).toBeNull();
    }

    const answerLabelText = messages.zh["conversation.content.answer"];
    const answerTextbox = screen.getByRole("textbox", {
      name: answerLabelText,
    }) as HTMLInputElement;
    const answerLabel = Array.from(container.querySelectorAll("label")).find(
      (element) => element.textContent === answerLabelText,
    );
    expect(answerLabel).toBeTruthy();
    expect(answerTextbox.id).toBeTruthy();
    expect(answerLabel?.getAttribute("for")).toBe(answerTextbox.id);

    const answerColorInput = container.querySelector<HTMLInputElement>(
      `input[type="color"][aria-label="${answerLabelText}"]`,
    );
    const reasoningColorInput = container.querySelector<HTMLInputElement>(
      'input[type="color"][aria-label="Reasoning"]',
    );
    expect(answerColorInput).toBeTruthy();
    expect(reasoningColorInput).toBeTruthy();

    fireEvent.change(answerColorInput!, { target: { value: "#c0ffee" } });
    fireEvent.change(reasoningColorInput!, { target: { value: "#123456" } });

    expect(onChange).toHaveBeenNthCalledWith(1, { answer: "#c0ffee" });
    expect(onChange).toHaveBeenNthCalledWith(2, {
      answer: "#b99545",
      reasoning: "#123456",
    });
  });
});
