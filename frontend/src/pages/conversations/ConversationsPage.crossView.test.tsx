/* @vitest-environment jsdom */

import {
  cleanup,
  configure,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import {
  defaultSettings,
  type AppSettings,
  type SettingsPanelId,
} from "../../store/settings/settingsSchema";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";
import type {
  ConversationAdapter,
  ConversationCardKindDefinition,
  ConversationCardRenderer,
  ConversationContentNode,
  ConversationSearchHit,
  ConversationSessionDetail,
  ConversationSessionListItem,
  ConversationTurnDetail,
} from "../../types";
import {
  ConversationCardKindRegistryProvider,
  type ConversationCardKindAdapterSource,
} from "../../components/conversations/ConversationCardKindRegistry";
import { ConversationsPage } from "./ConversationsPage";

const getConversationSessionMock = vi.hoisted(() => vi.fn());
const exportConversationSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const searchHarness = vi.hoisted(() => ({
  cardKinds: [] as string[],
  enabled: false,
  hits: [] as ConversationSearchHit[],
}));

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({ startSync: vi.fn(), taskFor: () => null }),
}));

vi.mock("../../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({
    rebuild: vi.fn(),
    refresh: vi.fn(),
    status: { health: "ready" },
    task: null,
  }),
}));

vi.mock("../../app/backgroundTasks/ConversationSearchProvider", async () => {
  const React = await vi.importActual<typeof import("react")>("react");
  return {
    ConversationSearchProvider: ({ children }: { children: unknown }) =>
      children,
    useOptionalConversationSearch: () => {
      const [dialogOpen, setDialogOpen] = React.useState(false);
      if (!searchHarness.enabled) return null;
      return {
        activeTask: null,
        cancelActiveSearch: async () => {},
        clearLastError: () => {},
        committedAdapterId: null,
        committedCardKinds: [],
        committedIncludesPrompts: true,
        committedQuery: "config",
        committedRecordKind: "session",
        committedSemanticRoles: [],
        confirmConflictReplace: async () => {},
        dialogOpen,
        dismissConflictKeepWaiting: () => {},
        getTaskRecordKind: () => "session",
        lastError: null,
        loadMore: async () => {},
        loading: false,
        loadingMore: false,
        openResultForTask: async () => {},
        pendingConflict: null,
        result: {
          cardKinds: searchHarness.cardKinds,
          hits: searchHarness.hits,
          includePrompts: true,
          query: "config",
          recordKind: "session",
          semanticRoles: [],
          totalCount: searchHarness.hits.length,
        },
        setDialogOpen,
        submitSearch: async () => {},
      };
    },
  };
});

let testSettings: AppSettings = defaultSettings;

vi.mock("../../store/settings/useAppSettings", async () => {
  const actual = await vi.importActual<
    typeof import("../../store/settings/useAppSettings")
  >("../../store/settings/useAppSettings");
  return {
    ...actual,
    useAppSettings: () => ({
      resetSettings: vi.fn(),
      retrySave: vi.fn(),
      setColumnLayout: vi.fn(),
      setColumnLayoutAsync: vi.fn().mockResolvedValue(undefined),
      settings: testSettings,
      settingsError: null,
      settingsLoaded: true,
      storageInfo: {},
      updateSetting: vi.fn(),
    }),
  };
});

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    exportConversationSession: exportConversationSessionMock,
    getConversationSession: getConversationSessionMock,
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
  };
});

const now = "2026-11-09T00:00:00Z";
const SESSION_ID = "alpha-session-1";
const ALL_CARD_KINDS = [
  "answer",
  "codex.tool",
  "codex.command",
  "codex.file_change",
  "codex.mcp",
  "codex.skill",
];

configure({ asyncUtilTimeout: 5_000 });

function settingsWithConversationDefaults(
  overrides: Partial<AppSettings["conversations"]>,
): AppSettings {
  return {
    ...defaultSettings,
    conversations: { ...defaultSettings.conversations, ...overrides },
  };
}

function createMockLocalStorage(): Storage {
  const store = new Map<string, string>();
  return {
    get length() {
      return store.size;
    },
    clear() {
      store.clear();
    },
    getItem(key) {
      return store.get(key) ?? null;
    },
    key(index) {
      return Array.from(store.keys())[index] ?? null;
    },
    removeItem(key) {
      store.delete(key);
    },
    setItem(key, value) {
      store.set(key, String(value));
    },
  };
}

function cardKind(
  id: string,
  semanticRole: string,
  label: string,
  renderer: ConversationCardRenderer = "markdown",
): ConversationCardKindDefinition {
  return {
    allowed_renderers: [renderer],
    default_renderer: renderer,
    id,
    label,
    semantic_role: semanticRole,
  };
}

const baseAdapter: ConversationAdapter = {
  capabilities: ["probe", "read_session"],
  content_hash: "adapter-hash",
  created_at: now,
  enabled: true,
  executable_path: "/tmp/codex-adapter",
  id: "codex",
  input_kinds: ["directory"],
  kind: "external",
  manifest_path: "/tmp/codex-adapter.json",
  name: "Codex",
  protocol_version: 1,
  trust_state: "trusted",
  trusted_hash: "adapter-hash",
  updated_at: now,
  version: "0.1.0",
};

const codexAdapter: ConversationAdapter = {
  ...baseAdapter,
  card_kinds: [
    cardKind("codex.answer", "answer", "Answer"),
    cardKind("codex.tool", "tool", "Tool call", "plain"),
    cardKind("codex.command", "command", "Command", "command"),
    cardKind("codex.file_change", "file-change", "File change", "diff"),
    cardKind("codex.mcp", "mcp", "MCP call", "json"),
    cardKind("codex.skill", "skill", "Skill", "path"),
  ],
};

const antigravityAdapter: ConversationAdapter = {
  ...baseAdapter,
  id: "antigravity",
  name: "Antigravity",
  card_kinds: [
    cardKind("antigravity.answer", "answer", "Answer"),
    cardKind("antigravity.tool", "tool", "Tool call", "plain"),
    cardKind("antigravity.file_change", "file-change", "File change", "diff"),
    cardKind("antigravity.mcp", "mcp", "MCP call", "json"),
  ],
};

const registryAdapters: ConversationCardKindAdapterSource[] = [
  codexAdapter,
  antigravityAdapter,
];

let testQueryClient: QueryClient;

describe("ConversationsPage cross-view content card integration", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    testQueryClient = new QueryClient({
      defaultOptions: {
        queries: { gcTime: 0, retry: false, staleTime: 60_000 },
      },
    });
    localStorage.removeItem("assetiweave.locale");
    window.scrollTo = vi.fn();
    stubLayout();
    testSettings = defaultSettings;
    searchHarness.enabled = false;
    searchHarness.hits = [];
    searchHarness.cardKinds = [];
    listConversationAdaptersMock
      .mockReset()
      .mockResolvedValue(registryAdapters);
    listConversationSessionsMock
      .mockReset()
      .mockResolvedValue(sessionListItems());
    exportConversationSessionMock.mockReset().mockResolvedValue({
      dry_run: false,
      output_path: "/tmp/assetiweave-export/preview.md",
      session_id: SESSION_ID,
      turn_ids: [],
    });
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (sessionId: string) =>
        sessionDetail(sessionId),
      );
  });

  afterEach(() => {
    resetWorkspaceUiStores();
    cleanup();
    testQueryClient.clear();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  it("keeps inline toolbar chips, popover rows, export panel rows and search chips in the same global order", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardOrder: ["tool", "skill", "answer", "mcp"],
      contentCardToolbarLimit: 8,
    });
    const expectedOrder = [
      "tool",
      "skill",
      "answer",
      "mcp",
      "file-change",
      "command",
    ];
    searchHarness.enabled = true;
    searchHarness.cardKinds = ALL_CARD_KINDS;
    searchHarness.hits = [
      searchHit("codex.tool", "tool-part-node", "tool-part"),
      searchHit("codex.command", "command-part-node", "command-part"),
      searchHit(
        "codex.file_change",
        "file-change-part-node",
        "file-change-part",
      ),
      searchHit("codex.mcp", "mcp-part-node", "mcp-part"),
      searchHit("codex.skill", "skill-part-node", "skill-part"),
      searchHit("answer", "answer-part-node", "answer-part"),
    ];
    renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    await waitFor(() =>
      expect(
        Array.from(
          document.querySelectorAll<HTMLElement>("[data-content-chip-key]"),
          (chip) => chip.getAttribute("data-content-chip-key"),
        ),
      ).toEqual(expectedOrder),
    );
    expectNoRawTranslationKeys();

    fireEvent.click(screen.getByRole("button", { name: "Filter" }));
    const popover = await screen.findByRole("dialog", {
      name: "Content card filter",
    });
    expectNoRawTranslationKeys(popover);
    expect(
      Array.from(
        popover.querySelectorAll<HTMLElement>("[data-content-filter-row]"),
        (row) => row.getAttribute("data-content-filter-row"),
      ),
    ).toEqual(expectedOrder);
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Content card filter" }),
      ).toBeNull(),
    );

    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    const exportDialog = await screen.findByRole("dialog", {
      name: "Export Markdown",
    });
    expectNoRawTranslationKeys(exportDialog);
    expect(
      Array.from(
        exportDialog.querySelectorAll<HTMLElement>("[data-content-filter-key]"),
        (row) => row.getAttribute("data-content-filter-key"),
      ),
    ).toEqual(expectedOrder);
    expect(
      exportDialog.querySelector("[data-content-filter-popover]"),
    ).toBeNull();
    fireEvent.click(
      within(exportDialog).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    await screen.findByRole("searchbox");
    await waitFor(() => {
      expect(
        Array.from(
          document.querySelectorAll<HTMLElement>("[data-search-filter-chip]"),
          (chip) => chip.getAttribute("data-search-filter-chip"),
        ),
      ).toEqual(["prompt", ...expectedOrder]);
      expectNoRawTranslationKeys();
    });
  }, 15_000);

  it("applies global defaults on open and live until overridden while keeping the export draft isolated", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { command: false, skill: false },
      contentCardToolbarLimit: 8,
    });
    const view = renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    await waitFor(() => expect(visibleContentTypes()).not.toContain("command"));
    expect(visibleContentTypes()).not.toContain("skill");
    expect(visibleContentTypes()).toContain("tool");
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    // A global default change affects types without a current-window override.
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { command: true, skill: false },
      contentCardToolbarLimit: 8,
    });
    view.rerender(pageElement());
    await waitFor(() => expect(visibleContentTypes()).toContain("command"));
    expect(visibleContentTypes()).not.toContain("skill");

    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { command: false, skill: false },
      contentCardToolbarLimit: 8,
    });
    view.rerender(pageElement());
    await waitFor(() => expect(visibleContentTypes()).not.toContain("command"));

    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    const exportDialog = await screen.findByRole("dialog", {
      name: "Export Markdown",
    });
    const exportCheckbox = (name: RegExp) =>
      within(exportDialog).getByRole("checkbox", { name });
    expect(exportCheckbox(/Command/).getAttribute("aria-checked")).toBe(
      "false",
    );
    expect(exportCheckbox(/Skill/).getAttribute("aria-checked")).toBe("false");
    expect(exportCheckbox(/Answer text/).getAttribute("aria-checked")).toBe(
      "true",
    );

    // Draft edits inside the export dialog stay out of browse state/overrides.
    fireEvent.click(exportCheckbox(/Command/));
    await waitFor(() =>
      expect(exportCheckbox(/Command/).getAttribute("aria-checked")).toBe(
        "true",
      ),
    );
    expect(visibleContentTypes()).not.toContain("command");
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    fireEvent.click(screen.getByRole("button", { name: "Confirm export" }));
    await waitFor(() =>
      expect(exportConversationSessionMock).toHaveBeenCalledWith(
        SESSION_ID,
        "~/Desktop/assetiweave-conversations",
        false,
        [],
        expect.objectContaining({ answer: true, command: true, skill: false }),
      ),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );
    expect(visibleContentTypes()).not.toContain("command");
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});
  }, 15_000);

  it("auto-expands a default-hidden card from a search hit with only that explicit override", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
      contentCardToolbarLimit: 8,
    });
    searchHarness.enabled = true;
    searchHarness.cardKinds = ["answer", "tool"];
    searchHarness.hits = [searchHit("tool", "tool-part-node", "tool-part")];

    renderPage();
    await screen.findByRole("button", { name: "Open session Alpha 01" });
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const hitButton = await waitFor(() => {
      const button = document.querySelector<HTMLButtonElement>(
        "[data-hit-key] button",
      );
      expect(button).not.toBeNull();
      return button!;
    });
    fireEvent.click(hitButton);

    await screen.findByRole("button", { name: "Back to Search Results" });
    await waitFor(() =>
      expect(
        document.querySelector('[data-content-type="tool"]'),
      ).not.toBeNull(),
    );
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ tool: true });
    await waitFor(() => {
      const toolChip = document.querySelector<HTMLElement>(
        '[data-content-chip-key="tool"]',
      );
      expect(toolChip).not.toBeNull();
      expect(toolChip?.getAttribute("aria-checked")).toBe("true");
    });
  }, 15_000);

  it("runs popover batch actions and restores global defaults, clearing explicit overrides", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
      contentCardToolbarLimit: 8,
    });
    renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });
    await waitFor(() => expect(visibleContentTypes()).not.toContain("tool"));
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    fireEvent.click(screen.getByRole("button", { name: "Filter 5/6" }));
    const popover = await screen.findByRole("dialog", {
      name: "Content card filter",
    });
    const row = (key: string) =>
      popover.querySelector<HTMLElement>(`[data-content-filter-row="${key}"]`)!;
    const checkbox = (key: string) => within(row(key)).getByRole("checkbox");
    expect(checkbox("tool").getAttribute("aria-checked")).toBe("false");
    expect(row("tool").textContent).toContain("Hidden by default");
    expect(checkbox("answer").getAttribute("aria-checked")).toBe("true");

    fireEvent.click(
      within(popover).getByRole("button", { name: "Select all" }),
    );
    await waitFor(() =>
      expect(checkbox("tool").getAttribute("aria-checked")).toBe("true"),
    );
    expect(visibleContentTypes()).toContain("tool");
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ tool: true });

    fireEvent.click(
      within(popover).getByRole("button", { name: "Answer only" }),
    );
    await waitFor(() => expect(visibleContentTypes()).toEqual(["answer"]));
    expect(checkbox("tool").getAttribute("aria-checked")).toBe("false");

    fireEvent.click(within(popover).getByRole("button", { name: "Invert" }));
    await waitFor(() => expect(visibleContentTypes()).not.toContain("answer"));
    expect(visibleContentTypes()).toContain("tool");
    expect(visibleContentTypes()).toContain("command");

    fireEvent.click(
      within(row("tool")).getByRole("button", {
        name: "Only show Tool call",
      }),
    );
    await waitFor(() => expect(visibleContentTypes()).toEqual(["tool"]));
    expect(checkbox("tool").getAttribute("aria-checked")).toBe("true");

    fireEvent.click(
      within(popover).getByRole("button", { name: "Restore defaults" }),
    );
    await waitFor(() => expect(visibleContentTypes()).not.toContain("tool"));
    expect(visibleContentTypes()).toContain("answer");
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});
    expect(checkbox("tool").getAttribute("aria-checked")).toBe("false");
  }, 15_000);

  it("keeps only the filter trigger at limit 0 while popover and export panel stay functional", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { skill: false },
      contentCardToolbarLimit: 0,
    });
    renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    await waitFor(() =>
      expect(document.querySelectorAll("[data-content-chip-key]")).toHaveLength(
        0,
      ),
    );
    expect(screen.queryAllByRole("switch")).toHaveLength(0);
    expect(document.querySelector('[data-content-type="skill"]')).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Filter 5/6" }));
    const popover = await screen.findByRole("dialog", {
      name: "Content card filter",
    });
    expect(popover.querySelectorAll("[data-content-filter-row]")).toHaveLength(
      6,
    );
    expect(
      within(popover)
        .getByRole("checkbox", { name: /Skill/ })
        .getAttribute("aria-checked"),
    ).toBe("false");

    fireEvent.click(
      within(popover).getByRole("button", { name: "Select all" }),
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-content-type="skill"]'),
      ).not.toBeNull(),
    );
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ skill: true });
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Content card filter" }),
      ).toBeNull(),
    );

    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    const exportDialog = await screen.findByRole("dialog", {
      name: "Export Markdown",
    });
    expect(
      exportDialog.querySelectorAll("[data-content-filter-key]"),
    ).toHaveLength(6);
    expect(
      exportDialog.querySelector("[data-content-filter-popover]"),
    ).toBeNull();
    expect(screen.queryByRole("separator")).toBeNull();
    const exportSkill = within(exportDialog).getByRole("checkbox", {
      name: /Skill/,
    });
    expect(exportSkill.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(exportSkill);
    await waitFor(() =>
      expect(exportSkill.getAttribute("aria-checked")).toBe("false"),
    );
    expect(
      document.querySelector('[data-content-type="skill"]'),
    ).not.toBeNull();
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ skill: true });
    fireEvent.click(
      within(exportDialog).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );
  }, 15_000);
});

function expectNoRawTranslationKeys(container: ParentNode = document.body) {
  const root = container as HTMLElement;
  const markup = root.innerHTML ?? root.textContent ?? "";
  expect(markup).not.toMatch(
    /(?:conversation\.(?:content|search|export)|settings\.conversation\.contentCard)[\w.-]*/,
  );
  expect(root.textContent ?? "").not.toContain("{{");
}

function visibleContentTypes(): string[] {
  return Array.from(
    new Set(
      Array.from(
        document.querySelectorAll<HTMLElement>("[data-content-type]"),
        (node) => node.getAttribute("data-content-type") ?? "",
      ),
    ),
  ).sort();
}

function pageElement(
  onOpenSettings: (panel?: SettingsPanelId) => void = vi.fn(),
) {
  return (
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider>
        <ConversationCardKindRegistryProvider>
          <ConversationsPage
            appShortcuts={[]}
            onManualOpen={vi.fn()}
            onOpenSettings={onOpenSettings}
            recordKind="session"
          />
        </ConversationCardKindRegistryProvider>
      </I18nProvider>
    </QueryClientProvider>
  );
}

function renderPage(onOpenSettings?: (panel?: SettingsPanelId) => void) {
  return render(pageElement(onOpenSettings));
}

/** jsdom has no layout: give the scroll surface a bounded viewport so virtualization mounts rows. */
function stubLayout() {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return this.hasAttribute("data-render-safe-scroll-surface") ? 640 : 0;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 1200,
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get: () => 132,
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly callback: ResizeObserverCallback;
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback;
      }
      observe(target: Element) {
        if (!target.hasAttribute("data-render-safe-scroll-surface")) return;
        queueMicrotask(() =>
          this.callback(
            [
              {
                target,
                contentRect: {
                  height: (target as HTMLElement).clientHeight,
                  width: (target as HTMLElement).clientWidth,
                },
              } as ResizeObserverEntry,
            ],
            this as unknown as ResizeObserver,
          ),
        );
      }
      unobserve() {}
      disconnect() {}
    },
  );
}

function sessionListItems(): ConversationSessionListItem[] {
  return [1, 2].map((index) => ({
    adapter_id: "codex",
    created_at: now,
    external_id: `alpha-${index}`,
    id: `alpha-session-${index}`,
    imported_at: now,
    missing: false,
    project_path: "/repo/alpha",
    source_id: "codex-live",
    title: `Alpha 0${index}`,
    turn_count: 1,
    updated_at: now,
  }));
}

function contentNode(
  turnId: string,
  partId: string,
  nodeType: string,
  semanticRole: string,
  content: string,
  renderer: ConversationContentNode["renderer"],
  role: ConversationContentNode["role"],
  nodeOrder: number,
): ConversationContentNode {
  return {
    command_label: null,
    content,
    cwd: null,
    exit_code: null,
    language: null,
    legacy_anchor_ids: [],
    locator: { node_order: nodeOrder, part_id: partId, turn_id: turnId },
    node_id: `${partId}-node`,
    node_order: nodeOrder,
    node_type: nodeType,
    part_id: partId,
    part_order: nodeOrder,
    renderer,
    role,
    semantic_role: semanticRole,
    source_execution_id: null,
    status: null,
    translated_content: null,
    turn_id: turnId,
    turn_order: 0,
  };
}

function sessionDetail(sessionId: string): ConversationSessionDetail {
  const session =
    sessionListItems().find((item) => item.id === sessionId) ??
    sessionListItems()[0]!;
  const turnId = `turn-${sessionId}`;
  const turnDetail: ConversationTurnDetail = {
    parts: [],
    projected_content_nodes: [
      contentNode(
        turnId,
        "answer-part",
        "codex.answer",
        "answer",
        "Final answer body.",
        "markdown",
        "assistant",
        0,
      ),
      contentNode(
        turnId,
        "tool-part",
        "codex.tool",
        "tool",
        "Tool output body.",
        "plain",
        "tool",
        1,
      ),
      contentNode(
        turnId,
        "command-part",
        "codex.command",
        "command",
        "npm test",
        "command",
        "tool",
        2,
      ),
      contentNode(
        turnId,
        "file-change-part",
        "codex.file_change",
        "file-change",
        "--- a/file.ts\n+++ b/file.ts\n@@ -1 +1 @@\n-old\n+new",
        "diff",
        "tool",
        3,
      ),
      contentNode(
        turnId,
        "mcp-part",
        "codex.mcp",
        "mcp",
        '{"ok":true}',
        "json",
        "tool",
        4,
      ),
      contentNode(
        turnId,
        "skill-part",
        "codex.skill",
        "skill",
        "Skill instructions body.",
        "path",
        "tool",
        5,
      ),
    ],
    turn: {
      id: turnId,
      imported_at: now,
      prompt: "Prompt",
      session_id: sessionId,
      started_at: now,
      title: "Turn",
      turn_index: 0,
    },
  };
  return { session, turns: [turnDetail] };
}

function searchHit(
  cardType: string,
  blockId = `${cardType.replace(/\W+/g, "-")}-node`,
  partId = `${cardType.replace(/\W+/g, "-")}-part`,
): ConversationSearchHit {
  return {
    block_id: blockId,
    card_type: cardType,
    part_id: partId,
    prompt_title: "config",
    score: 10,
    session: sessionListItems()[0]!,
    snippet: `Snippet for ${cardType}`,
    turn_id: `turn-${SESSION_ID}`,
    turn_index: 0,
  };
}
