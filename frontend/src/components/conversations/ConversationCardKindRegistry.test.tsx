/* @vitest-environment jsdom */

import { act, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import {
  ConversationCardKindIcon,
  ConversationCardKindRegistryProvider,
  conversationCardGroupKeyFor,
  isAnswerConversationCardKind,
  useConversationCardKindRegistry,
} from "./ConversationCardKindRegistry";

const listAdapters = vi.hoisted(() => vi.fn());
vi.mock("../../services/conversations", () => ({
  listConversationAdapters: listAdapters,
}));

afterEach(() => {
  vi.clearAllMocks();
});

it("registers Manifest labels and keeps icon hints inside the controlled icon set", async () => {
  listAdapters.mockResolvedValue([
    {
      card_kinds: [
        {
          id: "claude-code.reasoning",
          semantic_role: "reasoning",
          label: "Reasoning trace",
          default_renderer: "markdown",
          allowed_renderers: ["markdown"],
          icon_hint: "brain",
        },
      ],
    },
  ]);

  function Probe() {
    const { definitions } = useConversationCardKindRegistry();
    const definition = definitions.get("claude-code.reasoning");
    return (
      <div>
        <span>{definition?.label ?? "missing"}</span>
        <ConversationCardKindIcon
          iconHint={definition?.icon_hint}
          renderer="markdown"
        />
      </div>
    );
  }

  render(
    <ConversationCardKindRegistryProvider>
      <Probe />
    </ConversationCardKindRegistryProvider>,
  );
  await act(async () => undefined);

  expect(screen.getByText("Reasoning trace")).toBeTruthy();
  expect(document.querySelector("svg.lucide-brain")).toBeTruthy();
});

it("falls back to the renderer icon for an unknown Manifest icon hint", () => {
  render(
    <ConversationCardKindIcon iconHint="adapter-owned-svg" renderer="json" />,
  );
  expect(document.querySelector("svg.lucide-braces")).toBeTruthy();
});

it("uses the Core built-in icon before the renderer fallback", () => {
  render(<ConversationCardKindIcon kind="tool" renderer="plain" />);
  expect(document.querySelector("svg.lucide-wrench")).toBeTruthy();
});

it("resolves namespaced cards to their aggregate key and only drops answer", () => {
  const definition = {
    id: "claude-code.command",
    semantic_role: "command",
    label: "Command",
    default_renderer: "command" as const,
    allowed_renderers: ["command" as const],
  };

  expect(
    conversationCardGroupKeyFor(definition.id, definition.semantic_role),
  ).toBe("command");
  expect(
    isAnswerConversationCardKind(definition.id, definition.semantic_role),
  ).toBe(false);
  expect(isAnswerConversationCardKind("claude-code.answer", "answer")).toBe(
    true,
  );
  expect(
    isAnswerConversationCardKind("claude-code.reasoning", "reasoning"),
  ).toBe(false);
});

it("refreshes after Adapter changes without retaining an uninstalled Manifest definition", async () => {
  listAdapters
    .mockResolvedValueOnce([
      {
        card_kinds: [
          {
            id: "custom.trace",
            semantic_role: "reasoning",
            label: "Custom trace",
            default_renderer: "json",
            allowed_renderers: ["json"],
          },
        ],
      },
    ])
    .mockResolvedValueOnce([]);

  function Probe() {
    const { definitions } = useConversationCardKindRegistry();
    return (
      <span>{definitions.get("custom.trace")?.label ?? "unregistered"}</span>
    );
  }

  render(
    <ConversationCardKindRegistryProvider>
      <Probe />
    </ConversationCardKindRegistryProvider>,
  );
  expect(await screen.findByText("Custom trace")).toBeTruthy();
  window.dispatchEvent(new Event("assetiweave:conversation-adapters-changed"));
  expect(await screen.findByText("unregistered")).toBeTruthy();
});

it("publishes aggregated groups with the fixed Answer skeleton", async () => {
  listAdapters.mockResolvedValue([
    {
      id: "antigravity",
      name: "Antigravity",
      card_kinds: [
        {
          id: "antigravity.answer",
          semantic_role: "answer",
          label: "Answer",
          default_renderer: "markdown",
          allowed_renderers: ["markdown"],
        },
        {
          id: "antigravity.tool",
          semantic_role: "tool",
          label: "Tool",
          default_renderer: "plain",
          allowed_renderers: ["plain"],
        },
        {
          id: "antigravity.mcp",
          semantic_role: "mcp",
          label: "MCP",
          default_renderer: "json",
          allowed_renderers: ["json"],
        },
      ],
    },
    {
      id: "codex",
      name: "Codex",
      card_kinds: [
        {
          id: "codex.tool",
          semantic_role: "tool",
          label: "Tool",
          default_renderer: "plain",
          allowed_renderers: ["plain"],
        },
        {
          id: "codex.file-change",
          semantic_role: "file-change",
          label: "文件更改",
          default_renderer: "diff",
          allowed_renderers: ["diff"],
        },
      ],
    },
  ]);

  function Probe() {
    const { groups, answerCard } = useConversationCardKindRegistry();
    return (
      <span>
        {groups
          .map(
            (group) => `${group.kind}:${group.groupKey}:${group.adapterCount}`,
          )
          .join("|")}
        {` / ${answerCard.groupKey}`}
      </span>
    );
  }

  render(
    <ConversationCardKindRegistryProvider>
      <Probe />
    </ConversationCardKindRegistryProvider>,
  );

  expect(
    await screen.findByText(
      "shared:tool:2|scoped:file-change:1|scoped:mcp:1 / answer",
    ),
  ).toBeTruthy();
});

it("updates elected group labels reactively when i18n language changes at runtime", async () => {
  listAdapters.mockResolvedValue([
    {
      id: "antigravity",
      name: "Antigravity",
      card_kinds: [
        {
          id: "antigravity.plan",
          semantic_role: "plan",
          label: "Plan",
          labels: { zh: "任务列表", en: "Plan" },
          default_renderer: "markdown",
          allowed_renderers: ["markdown"],
        },
      ],
    },
    {
      id: "codex",
      name: "Codex",
      card_kinds: [
        {
          id: "codex.plan",
          semantic_role: "plan",
          label: "Plan",
          labels: { zh: "任务列表", en: "Plan" },
          default_renderer: "markdown",
          allowed_renderers: ["markdown"],
        },
      ],
    },
  ]);

  const i18n = createAppI18nSync("zh");
  function Probe() {
    const { groups } = useConversationCardKindRegistry();
    return <span>{groups[0]?.displayLabel ?? "loading"}</span>;
  }

  render(
    <I18nProvider i18n={i18n}>
      <ConversationCardKindRegistryProvider>
        <Probe />
      </ConversationCardKindRegistryProvider>
    </I18nProvider>,
  );

  expect(await screen.findByText("任务列表")).toBeTruthy();

  await act(async () => {
    await i18n.changeLanguage("en");
  });

  expect(await screen.findByText("Plan")).toBeTruthy();
});
