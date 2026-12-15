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
  ConversationContentNode,
  ConversationSearchHit,
  ConversationSessionDetail,
  ConversationSessionListItem,
  ConversationTurnDetail,
} from "../../types";
import { ConversationsPage } from "./ConversationsPage";

const getConversationSessionMock = vi.hoisted(() => vi.fn());
const exportConversationSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const searchHarness = vi.hoisted(() => ({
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
          cardKinds: [],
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

let testQueryClient: QueryClient;

describe("ConversationsPage content visibility overlay", () => {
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
    listConversationAdaptersMock.mockReset().mockResolvedValue([adapter]);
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

  it("hides default-hidden cards on open and applies global default changes immediately until overridden", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
    });
    const view = renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    const toolToggle = await screen.findByRole("switch", {
      name: "Show or hide Tool calls (1 cards)",
    });
    expect(toolToggle.getAttribute("aria-checked")).toBe("false");
    expect(document.querySelector('[data-content-type="tool"]')).toBeNull();
    expect(
      document.querySelector('[data-content-type="answer"]'),
    ).not.toBeNull();

    // Global default turned back on: the un-overridden type appears immediately.
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: {},
    });
    view.rerender(pageElement());
    await waitFor(() =>
      expect(
        screen
          .getByRole("switch", { name: "Show or hide Tool calls (1 cards)" })
          .getAttribute("aria-checked"),
      ).toBe("true"),
    );
    expect(document.querySelector('[data-content-type="tool"]')).not.toBeNull();

    // Global default off again still hides the un-overridden type.
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
    });
    view.rerender(pageElement());
    await waitFor(() =>
      expect(document.querySelector('[data-content-type="tool"]')).toBeNull(),
    );

    // Toggling the chip writes an explicit override that beats the default.
    fireEvent.click(
      screen.getByRole("switch", { name: "Show or hide Tool calls (1 cards)" }),
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-content-type="tool"]'),
      ).not.toBeNull(),
    );
    expect(
      screen
        .getByRole("switch", { name: "Show or hide Tool calls (1 cards)" })
        .getAttribute("aria-checked"),
    ).toBe("true");
  }, 15_000);

  it("auto-shows a default-hidden card type when jumping from a search hit", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
    });
    searchHarness.enabled = true;
    searchHarness.hits = [searchHit()];

    renderPage();
    await screen.findByRole("button", { name: "Open session Alpha 01" });

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    await screen.findByRole("searchbox");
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
      await screen.findByRole("switch", {
        name: "Show or hide Tool calls (1 cards)",
      }),
    ).toBeTruthy();
  }, 15_000);

  it("truncates inline toolbar chips to the configured global toolbar limit", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardToolbarLimit: 1,
    });
    const view = renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    await waitFor(() => expect(screen.getAllByRole("switch")).toHaveLength(1));
    expect(
      screen.getByRole("switch", {
        name: "Show or hide Answer text (1 cards)",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Export Markdown" }),
    ).toBeTruthy();

    testSettings = settingsWithConversationDefaults({
      contentCardToolbarLimit: 0,
    });
    view.rerender(pageElement());
    await waitFor(() =>
      expect(screen.queryAllByRole("switch")).toHaveLength(0),
    );
    expect(
      screen.getByRole("button", { name: "Export Markdown" }),
    ).toBeTruthy();
  }, 15_000);

  it("restores global defaults from the filter popover and clears explicit overrides", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
    });
    renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });
    await waitFor(() =>
      expect(document.querySelector('[data-content-type="tool"]')).toBeNull(),
    );

    fireEvent.click(screen.getByRole("button", { name: "Filter 1/2" }));
    expect(
      screen.getByRole("dialog", { name: "Content card filter" }),
    ).toBeTruthy();
    fireEvent.click(
      screen.getByRole("checkbox", {
        name: "Show or hide Tool calls (1 cards)",
      }),
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-content-type="tool"]'),
      ).not.toBeNull(),
    );
    expect(screen.getByRole("button", { name: "Filter" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Restore defaults" }));
    await waitFor(() =>
      expect(document.querySelector('[data-content-type="tool"]')).toBeNull(),
    );
    expect(screen.getByRole("button", { name: "Filter 1/2" })).toBeTruthy();
  }, 15_000);

  it("opens the content card settings panel from the filter popover footer", async () => {
    const onOpenSettings = vi.fn<(panel?: SettingsPanelId) => void>();
    renderPage(onOpenSettings);

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    fireEvent.click(await screen.findByRole("button", { name: "Filter" }));
    fireEvent.click(
      screen.getByRole("button", {
        name: "Manage order & default visibility…",
      }),
    );
    expect(onOpenSettings).toHaveBeenCalledWith("conversations.sessions");
    expect(
      screen.queryByRole("dialog", { name: "Content card filter" }),
    ).toBeNull();
  }, 15_000);

  it("seeds the export draft from effective visibility and keeps dialog edits out of browse state", async () => {
    testSettings = settingsWithConversationDefaults({
      contentCardDefaultVisibility: { tool: false },
      contentCardOrder: ["tool", "answer"],
    });
    renderPage();

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });
    await waitFor(() =>
      expect(document.querySelector('[data-content-type="tool"]')).toBeNull(),
    );
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    // Opening the export dialog seeds the draft from effective visibility
    // (global default hidden tool), ordered by the global contentCardOrder.
    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    let dialog = await screen.findByRole("dialog", {
      name: "Export Markdown",
    });
    const dialogCheckbox = (name: string) =>
      within(dialog).getByRole("checkbox", { name });
    await waitFor(() =>
      expect(
        within(dialog)
          .getAllByRole("listitem")
          .map((row) => row.getAttribute("aria-label")),
      ).toEqual(["Tool calls", "Answer text"]),
    );
    expect(
      within(dialog).getByRole("listitem", { name: "Tool calls" }).textContent,
    ).toContain("Hidden by default");
    expect(
      dialogCheckbox("Show or hide Answer text (1 cards)").getAttribute(
        "aria-checked",
      ),
    ).toBe("true");
    expect(
      dialogCheckbox("Show or hide Tool calls (1 cards)").getAttribute(
        "aria-checked",
      ),
    ).toBe("false");
    expect(dialog.querySelector("[data-content-filter-popover]")).toBeNull();
    expect(screen.queryByRole("separator")).toBeNull();

    // Draft edit: only the dialog checkbox changes, not browse overrides/content.
    fireEvent.click(dialogCheckbox("Show or hide Tool calls (1 cards)"));
    await waitFor(() =>
      expect(
        dialogCheckbox("Show or hide Tool calls (1 cards)").getAttribute(
          "aria-checked",
        ),
      ).toBe("true"),
    );
    expect(document.querySelector('[data-content-type="tool"]')).toBeNull();
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    // Cancel and reopen: the draft restarts from the current effective visibility.
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );
    expect(document.querySelector('[data-content-type="tool"]')).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    dialog = await screen.findByRole("dialog", { name: "Export Markdown" });
    await waitFor(() =>
      expect(
        dialogCheckbox("Show or hide Tool calls (1 cards)").getAttribute(
          "aria-checked",
        ),
      ).toBe("false"),
    );

    // Confirm exports the draft visibility; browsing stays unpolluted.
    fireEvent.click(dialogCheckbox("Show or hide Tool calls (1 cards)"));
    fireEvent.click(screen.getByRole("button", { name: "Confirm export" }));
    await waitFor(() =>
      expect(exportConversationSessionMock).toHaveBeenCalledWith(
        SESSION_ID,
        "~/Desktop/assetiweave-conversations",
        false,
        [],
        { answer: true, tool: true },
      ),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );
    expect(document.querySelector('[data-content-type="tool"]')).toBeNull();
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({});

    // Explicit browse override shows up as the export draft's initial value and
    // survives draft edits and cancel.
    fireEvent.click(
      screen.getByRole("switch", { name: "Show or hide Tool calls (1 cards)" }),
    );
    await waitFor(() =>
      expect(
        document.querySelector('[data-content-type="tool"]'),
      ).not.toBeNull(),
    );
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ tool: true });

    fireEvent.click(screen.getByRole("button", { name: "Export Markdown" }));
    dialog = await screen.findByRole("dialog", { name: "Export Markdown" });
    await waitFor(() =>
      expect(
        dialogCheckbox("Show or hide Tool calls (1 cards)").getAttribute(
          "aria-checked",
        ),
      ).toBe("true"),
    );
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Answer only" }),
    );
    await waitFor(() =>
      expect(
        dialogCheckbox("Show or hide Tool calls (1 cards)").getAttribute(
          "aria-checked",
        ),
      ).toBe("false"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Export Markdown" }),
      ).toBeNull(),
    );
    expect(document.querySelector('[data-content-type="tool"]')).not.toBeNull();
    expect(
      useConversationUiStore.getState().slices.session.contentVisibility,
    ).toEqual({ tool: true });
  }, 15_000);
});

function pageElement(
  onOpenSettings: (panel?: SettingsPanelId) => void = vi.fn(),
) {
  return (
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider>
        <ConversationsPage
          appShortcuts={[]}
          onManualOpen={vi.fn()}
          onOpenSettings={onOpenSettings}
          recordKind="session"
        />
      </I18nProvider>
    </QueryClientProvider>
  );
}

function renderPage(onOpenSettings?: (panel?: SettingsPanelId) => void) {
  return render(pageElement(onOpenSettings));
}

/** jsdom 没有布局：给滚动容器一个稳定的有界视口，虚拟化才会真正生效。 */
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

const adapter: ConversationAdapter = {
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

function searchHit(): ConversationSearchHit {
  return {
    block_id: "tool-part-node",
    card_type: "codex.tool",
    part_id: "tool-part",
    turn_index: 0,
    prompt_title: "config",
    score: 10,
    session: sessionListItems()[0]!,
    snippet: "Tool output body.",
    turn_id: `turn-${SESSION_ID}`,
  };
}
