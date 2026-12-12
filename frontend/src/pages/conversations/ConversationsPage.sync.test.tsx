/* @vitest-environment jsdom */
import type { ConversationSessionDetail } from "../../types";

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { I18nProvider } from "../../i18n/I18nProvider";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { ConversationNavigationTarget } from "../../router/navigationTargets";
import type {
  ConversationAdapter,
  ConversationSessionListItem,
} from "../../types";
import { ConversationsPage } from "./ConversationsPage";

const startSyncMock = vi.hoisted(() => vi.fn());
const startWebCompanionSyncTaskMock = vi.hoisted(() => vi.fn());
const exportConversationSessionMock = vi.hoisted(() => vi.fn());
const getConversationSessionMock = vi.hoisted(() => vi.fn());
const getWebRecordSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const listWebRecordSessionsMock = vi.hoisted(() => vi.fn());
const searchConversationRecordsMock = vi.hoisted(() => vi.fn());
const conversationSyncTaskMock = vi.hoisted(() => ({
  current: null as null | Record<string, unknown>,
}));

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({
    startSync: startSyncMock,
    taskFor: (recordKind: "session" | "web") =>
      conversationSyncTaskMock.current?.record_kind === recordKind
        ? conversationSyncTaskMock.current
        : null,
  }),
}));

vi.mock("../../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({
    rebuild: vi.fn(),
    refresh: vi.fn(),
    status: { health: "ready" },
    task: null,
  }),
}));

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
      settings: defaultSettings,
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
    getWebRecordSession: getWebRecordSessionMock,
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
    listWebRecordSessions: listWebRecordSessionsMock,
    searchConversationRecords: searchConversationRecordsMock,
  };
});

vi.mock("../../services/accounts", async () => {
  const actual = await vi.importActual<typeof import("../../services/accounts")>(
    "../../services/accounts",
  );
  return {
    ...actual,
    startWebCompanionSyncTask: startWebCompanionSyncTaskMock,
  };
});

let testQueryClient: QueryClient;

describe("ConversationsPage sync scope", () => {
  beforeEach(() => {
    useNotificationStore.getState().clear();
    testQueryClient = new QueryClient({
      defaultOptions: {
        queries: {
          retry: false,
          gcTime: 0,
          staleTime: 0,
        },
      },
    });
    conversationSyncTaskMock.current = null;
    window.scrollTo = vi.fn();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    startSyncMock.mockReset().mockResolvedValue({
      adapter_id: null,
      dry_run: false,
      error: null,
      finished_at: null,
      id: "sync-1",
      result: null,
      source_id: null,
      started_at: "2026-06-15T00:00:00Z",
      status: "running",
    });
    startWebCompanionSyncTaskMock.mockReset().mockResolvedValue({
      id: "companion-sync-1",
      kind: "web_companion_sync",
      state: "running",
      result: null,
    });
    exportConversationSessionMock.mockReset().mockResolvedValue({
      dry_run: false,
      output_path: "/tmp/export/export-target.md",
      turn_ids: [],
      session_id: "session-export-target",
    });
    getConversationSessionMock
      .mockReset()
      .mockResolvedValue(conversationSessionDetail);
    getWebRecordSessionMock
      .mockReset()
      .mockResolvedValue(conversationSessionDetail);
    listConversationAdaptersMock.mockReset().mockResolvedValue([]);
    listConversationSessionsMock.mockReset().mockResolvedValue([]);
    listWebRecordSessionsMock.mockReset().mockResolvedValue([]);
    searchConversationRecordsMock.mockReset().mockResolvedValue({
      hits: [],
      query: "deploy",
      record_kind: "session",
      scope: {
        adapter_id: null,
        card_kinds: [],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        offset: 0,
        project_path: null,
        query: "deploy",
        record_kind: "session",
        since: null,
        timeline: false,
        until: null,
      },
      total_count: 0,
    });
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    cleanup();
    testQueryClient.clear();
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  function openContentSearchDialog() {
    const trigger = screen.getByRole("button", {
      name: "Search content and jump to cards...",
    });
    fireEvent.click(trigger);
    return screen.getByPlaceholderText(
      "Search content and jump to cards...",
    ) as HTMLInputElement;
  }

  it("syncs only conversation sessions from the conversations page", async () => {
    renderConversationsPage("session");

    fireEvent.click(screen.getByRole("button", { name: "Sync" }));

    await waitFor(() =>
      expect(startSyncMock).toHaveBeenCalledWith({
        dry_run: false,
        record_kind: "session",
        source_id: null,
      }),
    );
  });

  it("routes web records toolbar sync through the companion sync task", async () => {
    renderConversationsPage("web");

    fireEvent.click(screen.getByRole("button", { name: "Sync" }));

    await waitFor(() =>
      expect(startWebCompanionSyncTaskMock).toHaveBeenCalledWith({
        mode: "incremental",
      }),
    );
    expect(startSyncMock).not.toHaveBeenCalled();
  });

  it.each([
    ["session", "web"],
    ["web", "session"],
  ] as const)(
    "keeps %s sync available while %s records are syncing",
    async (pageRecordKind, runningRecordKind) => {
      conversationSyncTaskMock.current = {
        adapter_id: null,
        dry_run: false,
        error: null,
        finished_at: null,
        id: `sync-${runningRecordKind}`,
        record_kind: runningRecordKind,
        result: null,
        source_id: null,
        started_at: "2026-06-15T00:00:00Z",
        status: "running",
      };

      renderConversationsPage(pageRecordKind);

      const syncButton = screen.getByRole("button", {
        name: "Sync",
      }) as HTMLButtonElement;
      expect(syncButton.disabled).toBe(false);
      fireEvent.click(syncButton);
      if (pageRecordKind === "web") {
        await waitFor(() =>
          expect(startWebCompanionSyncTaskMock).toHaveBeenCalledWith({
            mode: "incremental",
          }),
        );
      } else {
        await waitFor(() =>
          expect(startSyncMock).toHaveBeenCalledWith({
            dry_run: false,
            record_kind: pageRecordKind,
            source_id: null,
          }),
        );
      }
    },
  );

  it("uses the notification outlet instead of an inline status report after exporting from detail view", async () => {
    listConversationAdaptersMock.mockResolvedValue([conversationAdapter]);
    listConversationSessionsMock.mockResolvedValue([conversationSession]);

    renderConversationsPage("session");

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Export target" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Export Markdown" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Confirm export" }),
    );

    await waitFor(() =>
      expect(exportConversationSessionMock).toHaveBeenCalledWith(
        "session-export-target",
        "~/Desktop/assetiweave-conversations",
        false,
        [],
        // 缺省可见性集合只保留 `Answer` 骨架；未列出的聚合键即「可见」。
        {
          answer: true,
        },
      ),
    );
    expect(useNotificationStore.getState().notifications[0]).toMatchObject({
      messageKey: "conversation.status.exported",
      tone: "success",
    });
    expect(screen.queryByText("Exported session Markdown")).toBeNull();
  });

  it("removes the detail toolbar so the reading area gets the freed space", async () => {
    listConversationAdaptersMock.mockResolvedValue([conversationAdapter]);
    listConversationSessionsMock.mockResolvedValue([conversationSession]);

    renderConversationsPage("session");
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Export target" }),
    );

    await waitFor(() =>
      expect(getConversationSessionMock).toHaveBeenCalledWith(
        "session-export-target",
      ),
    );
    expect(screen.queryByRole("region", { name: "对话记录操作栏" })).toBeNull();
    expect(
      screen.queryByPlaceholderText("搜索当前 Session 的问题..."),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "同步" })).toBeNull();
  });

  it("clears the previous preview and shows the detail skeleton while opening another session", async () => {
    let resolveSecondSession!: (detail: ConversationSessionDetail) => void;
    const secondSessionPromise = new Promise<ConversationSessionDetail>(
      (resolve) => {
        resolveSecondSession = resolve;
      },
    );
    listConversationAdaptersMock.mockResolvedValue([conversationAdapter]);
    listConversationSessionsMock.mockResolvedValue([
      conversationSession,
      secondConversationSession,
    ]);
    getConversationSessionMock.mockImplementation((sessionId: string) =>
      sessionId === secondConversationSession.id
        ? secondSessionPromise
        : Promise.resolve(conversationSessionDetail),
    );

    renderConversationsPage("session");

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Export target" }),
    );
    expect((await screen.findAllByText("Export turn")).length).toBeGreaterThan(
      0,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Back to apps / sessions" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Second target" }),
    );

    expect(screen.queryByText("Export turn")).toBeNull();
    expect(screen.getByText("Loading session...")).toBeTruthy();
    expect(document.querySelector(".app-skeleton-root")).toBeTruthy();

    resolveSecondSession(secondConversationSessionDetail);
    await waitFor(() =>
      expect(screen.getAllByText("Second turn").length).toBeGreaterThan(0),
    );
  });

  it("ignores an older session response after switching to a newer session", async () => {
    const firstSessionLoad = createDeferred<ConversationSessionDetail>();
    const secondSessionLoad = createDeferred<ConversationSessionDetail>();
    listConversationAdaptersMock.mockResolvedValue([conversationAdapter]);
    listConversationSessionsMock.mockResolvedValue([
      conversationSession,
      secondConversationSession,
    ]);
    getConversationSessionMock.mockImplementation((sessionId: string) =>
      sessionId === conversationSession.id
        ? firstSessionLoad.promise
        : secondSessionLoad.promise,
    );

    renderConversationsPage("session");

    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Export target" }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Back to apps / sessions" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Second target" }),
    );

    firstSessionLoad.resolve(conversationSessionDetail);
    await act(async () => undefined);
    expect(screen.queryByText("Export turn")).toBeNull();

    secondSessionLoad.resolve(secondConversationSessionDetail);
    await waitFor(() =>
      expect(screen.getAllByText("Second turn").length).toBeGreaterThan(0),
    );
  });

  it.each(["session", "web"] as const)(
    "opens a %s evidence target once and highlights its exact block",
    async (recordKind) => {
      const targetSession =
        recordKind === "web" ? webConversationSession : conversationSession;
      const targetDetail = {
        ...conversationSessionDetail,
        session: targetSession,
      };
      const navigationTarget: ConversationNavigationTarget = {
        blockId: "part-export-target-answer-node-0",
        nonce: `target-${recordKind}`,
        turnId: "turn-export-target",
        recordKind,
        sessionId: targetSession.id,
      };
      const onNavigationTargetConsumed = vi.fn();
      listConversationAdaptersMock.mockResolvedValue([
        recordKind === "web" ? webConversationAdapter : conversationAdapter,
      ]);
      (recordKind === "web"
        ? listWebRecordSessionsMock
        : listConversationSessionsMock
      ).mockResolvedValue([targetSession]);
      (recordKind === "web"
        ? getWebRecordSessionMock
        : getConversationSessionMock
      ).mockResolvedValue(targetDetail);

      const view = renderConversationsPage(recordKind, {
        navigationTarget,
        onNavigationTargetConsumed,
      });

      await waitFor(() => {
        expect(
          recordKind === "web"
            ? getWebRecordSessionMock
            : getConversationSessionMock,
        ).toHaveBeenCalledWith(targetSession.id);
      });
      const targetCard = await waitFor(() => {
        const element = document.querySelector(
          '[data-conversation-card-id="part-export-target-answer-node-0"]',
        );
        expect(element).toBeTruthy();
        return element as HTMLElement;
      });
      expect(targetCard.className).toContain("ring-2");
      expect(onNavigationTargetConsumed).toHaveBeenCalledTimes(1);
      expect(onNavigationTargetConsumed).toHaveBeenCalledWith(
        navigationTarget.nonce,
      );

      view.rerender(
        <QueryClientProvider client={testQueryClient}>
          <I18nProvider>
            <ConversationsPage
              appShortcuts={[]}
              navigationTarget={navigationTarget}
              onManualOpen={vi.fn()}
              onNavigationTargetConsumed={onNavigationTargetConsumed}
              onOpenSettings={vi.fn()}
              recordKind={recordKind}
            />
          </I18nProvider>
        </QueryClientProvider>,
      );
      await waitFor(() =>
        expect(onNavigationTargetConsumed).toHaveBeenCalledTimes(1),
      );
    },
  );

  it.each(["session", "web"] as const)(
    "coalesces session list typing before refreshing %s pages",
    async (recordKind) => {
      vi.useFakeTimers();
      try {
        renderConversationsPage(recordKind);

        await act(async () => undefined);
        const listSessionsMock =
          recordKind === "web"
            ? listWebRecordSessionsMock
            : listConversationSessionsMock;
        listSessionsMock.mockClear();

        const searchInput = screen.getByPlaceholderText(
          "Search sessions or projects...",
        ) as HTMLInputElement;
        fireEvent.change(searchInput, { target: { value: "d" } });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(300);
        });
        fireEvent.change(searchInput, { target: { value: "de" } });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(300);
        });
        fireEvent.change(searchInput, { target: { value: "deploy" } });

        expect(searchInput.value).toBe("deploy");
        expect(listSessionsMock).not.toHaveBeenCalled();

        await act(async () => {
          await vi.advanceTimersByTimeAsync(699);
        });

        expect(listSessionsMock).not.toHaveBeenCalled();

        await act(async () => {
          await vi.advanceTimersByTimeAsync(1);
        });
        await act(async () => undefined);

        expect(listSessionsMock).toHaveBeenCalledWith({
          limit: 100,
          offset: 0,
          query: "deploy",
        });
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it("submits session list search immediately from Enter or the search button", async () => {
    vi.useFakeTimers();
    try {
      renderConversationsPage("session");

      await act(async () => undefined);
      listConversationSessionsMock.mockClear();

      const searchInput = screen.getByPlaceholderText(
        "Search sessions or projects...",
      ) as HTMLInputElement;
      fireEvent.change(searchInput, { target: { value: "deploy" } });
      fireEvent.keyDown(searchInput, { key: "Enter" });
      await act(async () => undefined);

      expect(listConversationSessionsMock).toHaveBeenCalledWith({
        limit: 100,
        offset: 0,
        query: "deploy",
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(700);
      });

      expect(listConversationSessionsMock).toHaveBeenCalledTimes(1);
      listConversationSessionsMock.mockClear();

      fireEvent.change(searchInput, { target: { value: "rollback" } });
      fireEvent.click(screen.getByRole("button", { name: "Search sessions" }));
      await act(async () => undefined);

      expect(listConversationSessionsMock).toHaveBeenCalledWith({
        limit: 100,
        offset: 0,
        query: "rollback",
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it.each(["session", "web"] as const)(
    "does not auto-search while typing on %s pages, only submits on explicit Enter",
    async (recordKind) => {
      vi.useFakeTimers();
      try {
        renderConversationsPage(recordKind);

        const searchInput = openContentSearchDialog();
        fireEvent.change(searchInput, { target: { value: "d" } });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(300);
        });
        fireEvent.change(searchInput, { target: { value: "de" } });
        await act(async () => {
          await vi.advanceTimersByTimeAsync(300);
        });
        fireEvent.change(searchInput, { target: { value: "deploy" } });

        expect(searchInput.value).toBe("deploy");
        expect(screen.queryByText("Searching content...")).toBeNull();
        expect(searchConversationRecordsMock).not.toHaveBeenCalled();

        await act(async () => {
          await vi.advanceTimersByTimeAsync(1000);
        });

        expect(searchConversationRecordsMock).not.toHaveBeenCalled();

        fireEvent.keyDown(searchInput, { key: "Enter", keyCode: 13 });
        await act(async () => {
          await Promise.resolve();
        });

        expect(searchConversationRecordsMock).toHaveBeenCalledWith({
          card_kinds: [],
          content_types: [],
          include_cards: true,
          include_prompts: true,
          semantic_roles: [],
          limit: 50,
          query: "deploy",
          record_kind: recordKind,
        });
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it("submits content card search immediately from Enter or the search button", async () => {
    vi.useFakeTimers();
    try {
      renderConversationsPage("session");

      const searchInput = openContentSearchDialog();
      fireEvent.change(searchInput, { target: { value: "deploy" } });
      fireEvent.keyDown(searchInput, { key: "Enter" });

      await act(async () => undefined);

      expect(searchConversationRecordsMock).toHaveBeenCalledWith({
        card_kinds: [],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        query: "deploy",
        record_kind: "session",
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(700);
      });

      expect(searchConversationRecordsMock).toHaveBeenCalledTimes(1);
      searchConversationRecordsMock.mockClear();

      fireEvent.change(searchInput, { target: { value: "rollback" } });
      fireEvent.click(screen.getByRole("button", { name: "Search content" }));

      await act(async () => undefined);

      expect(searchConversationRecordsMock).toHaveBeenCalledWith({
        card_kinds: [],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        query: "rollback",
        record_kind: "session",
      });
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows explicit progress while content card search is running", async () => {
    let resolveSearch: (
      value: Awaited<ReturnType<typeof searchConversationRecordsMock>>,
    ) => void;
    searchConversationRecordsMock.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveSearch = resolve;
      }),
    );

    renderConversationsPage("session");

    const searchInput = openContentSearchDialog();
    fireEvent.change(searchInput, { target: { value: "deploy" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    expect(
      await screen.findByRole("progressbar", { name: "Searching content..." }),
    ).toBeTruthy();

    resolveSearch!({
      hits: [],
      query: "deploy",
      record_kind: "session",
      scope: {
        adapter_id: null,
        card_kinds: [],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        offset: 0,
        project_path: null,
        query: "deploy",
        record_kind: "session",
        since: null,
        timeline: false,
        until: null,
      },
      total_count: 0,
    });

    await waitFor(() =>
      expect(
        screen.queryByRole("progressbar", { name: "Searching content..." }),
      ).toBeNull(),
    );
  });

  it("switches to the hit app and project before opening a content search result", async () => {
    const opencodeAdapter: ConversationAdapter = {
      ...conversationAdapter,
      executable_path: "/tmp/opencode-adapter",
      id: "opencode",
      manifest_path: "/tmp/opencode-adapter.json",
      name: "OpenCode",
    };
    const opencodeSession: ConversationSessionListItem = {
      ...conversationSession,
      adapter_id: "opencode",
      id: "opencode-session-target",
      project_path: "/Users/util6/code-space/other-project",
      source_id: "opencode-live",
      title: "OpenCode target",
    };

    listConversationAdaptersMock.mockResolvedValue([
      opencodeAdapter,
      conversationAdapter,
    ]);
    listConversationSessionsMock.mockResolvedValue([
      opencodeSession,
      conversationSession,
    ]);
    searchConversationRecordsMock.mockResolvedValueOnce({
      hits: [
        {
          block_id: "part-export-target-answer",
          card_type: "answer",
          part_id: "part-export-target-answer",
          turn_index: 0,
          prompt_title: "Export turn",
          score: 100,
          session: conversationSession,
          snippet: "Export-ready answer.",
          turn_id: "turn-export-target",
        },
      ],
      query: "export",
      record_kind: "session",
      scope: searchScope("export", [
        "prompt",
        "answer",
        "tool",
        "command",
        "code",
        "result",
      ]),
      total_count: 1,
    });

    renderConversationsPage("session");

    expect(
      await screen.findByRole("button", {
        name: "Open session OpenCode target",
      }),
    ).toBeTruthy();

    const searchInput = openContentSearchDialog();
    fireEvent.change(searchInput, { target: { value: "export" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Open Answer text search result: Export target",
      }),
    );

    await waitFor(() =>
      expect(getConversationSessionMock).toHaveBeenLastCalledWith(
        "session-export-target",
      ),
    );
    expect(await screen.findAllByText("Export turn")).toHaveLength(1);
    expect(screen.getByRole("heading", { name: "Export target" })).toBeTruthy();
    expect(screen.getAllByText("Export-ready answer.")).toHaveLength(2);
  });

  it("groups search hits by card type and filters multiple result types from the header", async () => {
    searchConversationRecordsMock.mockResolvedValueOnce({
      hits: [
        searchHit("command-hit", "command", "command match"),
        searchHit("answer-hit-1", "answer", "answer match one"),
        searchHit("answer-hit-2", "answer", "answer match two"),
      ],
      query: "deploy",
      record_kind: "session",
      scope: searchScope("deploy", [
        "prompt",
        "answer",
        "tool",
        "command",
        "code",
        "result",
      ]),
      total_count: 3,
    });

    renderConversationsPage("session");

    const searchInput = openContentSearchDialog();
    fireEvent.change(searchInput, { target: { value: "deploy" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    const answerOne = await screen.findByText("answer match one");
    const answerTwo = screen.getByText("answer match two");
    const command = screen.getAllByText("command match")[0];

    expect(
      answerOne.compareDocumentPosition(command) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      answerTwo.compareDocumentPosition(command) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    const commandBadge = document.querySelector(
      '[data-search-card-type-badge="command"]',
    );
    // 徽章色由聚合键派生（不再有固定五卡片色表），因此断言「有颜色」而非某一固定色值。
    expect(commandBadge?.getAttribute("style")).toMatch(
      /background-color: rgba\(\d+, \d+, \d+, [\d.]+\)/,
    );
    expect(commandBadge?.getAttribute("style")).not.toContain(
      "rgba(113, 113, 122",
    );

    let resolveCommandSearch: (
      value: Awaited<ReturnType<typeof searchConversationRecordsMock>>,
    ) => void;
    searchConversationRecordsMock.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveCommandSearch = resolve;
      }),
    );

    // 聚合后的胶囊标签来自适配器声明（"Command"），不再是旧的 "Commands" 复数词条。
    // 标签随界面语言变化（声明 zh/en 或核心词条），按聚合键定位更稳。
    const commandChip = document.querySelector(
      '[data-search-filter-chip="command"]',
    );
    expect(commandChip).not.toBeNull();
    fireEvent.click(commandChip as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "应用筛选" }));

    await waitFor(() =>
      expect(searchConversationRecordsMock).toHaveBeenLastCalledWith({
        card_kinds: ["command"],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        query: "deploy",
        record_kind: "session",
      }),
    );
    expect(screen.queryByText("answer match one")).toBeNull();
    expect(screen.getAllByText("command match")[0]).toBeTruthy();

    let resolveCombinedSearch: (
      value: Awaited<ReturnType<typeof searchConversationRecordsMock>>,
    ) => void;
    searchConversationRecordsMock.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveCombinedSearch = resolve;
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Answer text" }));
    fireEvent.click(screen.getByRole("button", { name: "应用筛选" }));

    await waitFor(() =>
      expect(searchConversationRecordsMock).toHaveBeenLastCalledWith({
        card_kinds: ["command", "answer"],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        query: "deploy",
        record_kind: "session",
      }),
    );
    expect(screen.getAllByText("answer match one")[0]).toBeTruthy();
    expect(screen.getAllByText("command match")[0]).toBeTruthy();

    resolveCommandSearch!({
      hits: [searchHit("command-hit", "command", "command match")],
      query: "deploy",
      record_kind: "session",
      scope: searchScope("deploy", ["command"]),
      total_count: 1,
    });
    resolveCombinedSearch!({
      hits: [
        searchHit("answer-hit-1", "answer", "answer match one"),
        searchHit("command-hit", "command", "command match"),
      ],
      query: "deploy",
      record_kind: "session",
      scope: searchScope("deploy", ["answer", "command"]),
      total_count: 2,
    });

    await waitFor(() => {
      expect(screen.getAllByText("answer match one")[0]).toBeTruthy();
    });
    expect(screen.getAllByText("command match")[0]).toBeTruthy();
  });

  it("routes a single-host card filter into card kinds while prompt visibility stays independent", async () => {
    searchConversationRecordsMock.mockResolvedValueOnce({
      content_type_counts: { "claude-code.reasoning": 1, prompt: 1 },
      semantic_role_counts: { reasoning: 1 },
      hits: [
        searchHit("prompt-hit", "prompt", "prompt match"),
        searchHit("reasoning-hit", "claude-code.reasoning", "reasoning match"),
      ],
      query: "reasoning",
      record_kind: "session",
      scope: searchScope("reasoning", []),
      total_count: 2,
    });

    renderConversationsPage("session");
    const searchInput = openContentSearchDialog();
    fireEvent.change(searchInput, { target: { value: "reasoning" } });
    fireEvent.keyDown(searchInput, { key: "Enter", keyCode: 13 });
    await screen.findByRole(
      "button",
      { name: /Reasoning search result/ },
      { timeout: 5000 },
    );
    searchConversationRecordsMock.mockReturnValue(new Promise(() => undefined));

    fireEvent.click(screen.getByRole("button", { name: "Reasoning" }));
    fireEvent.click(screen.getByRole("button", { name: "应用筛选" }));
    await waitFor(() =>
      // 只有 claude-code 声明 `reasoning`，因此它是宿主专属项 → 走 card_kinds。
      expect(searchConversationRecordsMock).toHaveBeenLastCalledWith({
        card_kinds: ["claude-code.reasoning"],
        content_types: [],
        include_cards: true,
        include_prompts: true,
        semantic_roles: [],
        limit: 50,
        query: "reasoning",
        record_kind: "session",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Prompt" }));
    fireEvent.click(screen.getByRole("button", { name: "应用筛选" }));
    await waitFor(() =>
      expect(searchConversationRecordsMock).toHaveBeenLastCalledWith({
        card_kinds: ["claude-code.reasoning"],
        content_types: [],
        include_cards: true,
        include_prompts: false,
        semantic_roles: [],
        limit: 50,
        query: "reasoning",
        record_kind: "session",
      }),
    );
    expect(screen.queryByText("prompt match")).toBeNull();
    expect(
      screen.getAllByText(
        (_, el) => el?.textContent?.includes("reasoning match") ?? false,
      ).length,
    ).toBeGreaterThan(0);
  });

  it.each(["session", "web"] as const)(
    "waits for IME composition to finish before searching content cards on %s pages",
    async (recordKind) => {
      vi.useFakeTimers();
      try {
        renderConversationsPage(recordKind);

        const searchInput = openContentSearchDialog();
        fireEvent.compositionStart(searchInput);
        fireEvent.change(searchInput, {
          target: { value: "zhong" },
          nativeEvent: { isComposing: true },
        });

        expect(searchInput.value).toBe("zhong");

        await act(async () => {
          await vi.advanceTimersByTimeAsync(1000);
        });

        expect(screen.queryByText("Searching content...")).toBeNull();
        expect(searchConversationRecordsMock).not.toHaveBeenCalled();

        fireEvent.compositionEnd(searchInput, {
          data: "中",
          target: { value: "中" },
        });

        expect(searchInput.value).toBe("中");

        // Single Chinese character should not prematurely trigger search while typing a word
        await act(async () => {
          await vi.advanceTimersByTimeAsync(1500);
        });
        expect(searchConversationRecordsMock).not.toHaveBeenCalled();

        fireEvent.compositionStart(searchInput);
        fireEvent.change(searchInput, {
          target: { value: "中wen" },
          nativeEvent: { isComposing: true },
        });
        fireEvent.compositionEnd(searchInput, {
          data: "文",
          target: { value: "中文" },
        });

        expect(searchInput.value).toBe("中文");

        await act(async () => {
          await vi.advanceTimersByTimeAsync(1200);
        });
        expect(searchConversationRecordsMock).not.toHaveBeenCalled();

        fireEvent.keyDown(searchInput, { key: "Enter", keyCode: 13 });
        await act(async () => {
          await Promise.resolve();
        });

        expect(searchConversationRecordsMock).toHaveBeenCalledWith({
          card_kinds: [],
          content_types: [],
          include_cards: true,
          include_prompts: true,
          semantic_roles: [],
          limit: 50,
          query: "中文",
          record_kind: recordKind,
        });
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it("does not render inline sync progress banner on page when sync is running or completed", async () => {
    conversationSyncTaskMock.current = {
      id: "live-progress",
      status: "running",
      record_kind: "session",
      source_id: null,
      progress: { current_source_name: "Codex · 读取会话 1/3" },
    };
    renderConversationsPage("session");
    expect(screen.queryByText(/Codex · 读取会话 1\/3/)).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();

    conversationSyncTaskMock.current = {
      adapter_id: null,
      dry_run: false,
      error: null,
      finished_at: "2026-06-15T00:00:05Z",
      id: "sync-completed",
      record_kind: "web",
      result: { errors: [], results: [] },
      source_id: null,
      started_at: "2026-06-15T00:00:00Z",
      status: "completed",
    };
    renderConversationsPage("web");
    expect(screen.queryByText("Web record sync completed")).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("triggers catalog refresh when sync task transitions to completed without local progress banner", async () => {
    const initialRefreshCount = listConversationSessionsMock.mock.calls.length;
    conversationSyncTaskMock.current = {
      adapter_id: null,
      dry_run: false,
      error: null,
      finished_at: "2026-06-15T00:00:05Z",
      id: "sync-done-refresh",
      record_kind: "session",
      result: { errors: [], results: [] },
      source_id: null,
      started_at: "2026-06-15T00:00:00Z",
      status: "completed",
    };

    renderConversationsPage("session");

    await waitFor(() => {
      expect(listConversationSessionsMock.mock.calls.length).toBeGreaterThan(
        initialRefreshCount,
      );
    });
    expect(screen.queryByText("Sync completed")).toBeNull();
  });

  it("triggers incremental catalog refresh when an individual app finishes sync even if the task is still running", async () => {
    const initialRefreshCount = listConversationSessionsMock.mock.calls.length;
    conversationSyncTaskMock.current = {
      adapter_id: null,
      dry_run: false,
      error: null,
      finished_at: null,
      id: "sync-running-incremental",
      record_kind: "session",
      result: null,
      source_id: null,
      started_at: "2026-06-15T00:00:00Z",
      status: "running",
      progress: {
        completed_adapter_ids: ["codex"],
        completed_source_count: 1,
        current_source_name: null,
        phase: "syncing",
        total_source_count: 2,
      },
    };

    renderConversationsPage("session");

    await waitFor(() => {
      expect(listConversationSessionsMock.mock.calls.length).toBeGreaterThan(
        initialRefreshCount,
      );
    });
  });

  it("does not emit duplicate top-right error notifications when a background sync task fails", async () => {
    conversationSyncTaskMock.current = {
      adapter_id: null,
      dry_run: false,
      error: null,
      finished_at: null,
      id: "sync-failed-1",
      record_kind: "session",
      result: null,
      source_id: null,
      started_at: "2026-06-15T00:00:00Z",
      status: "running",
    };

    const view = renderConversationsPage("session");
    await waitFor(() =>
      expect(listConversationSessionsMock).toHaveBeenCalledTimes(1),
    );

    conversationSyncTaskMock.current = {
      ...conversationSyncTaskMock.current,
      error: { message: "Adapter crashed" },
      finished_at: "2026-06-15T00:01:00Z",
      status: "failed",
    };
    view.rerender(
      <QueryClientProvider client={testQueryClient}>
        <I18nProvider>
          <ConversationsPage
            appShortcuts={[]}
            onManualOpen={vi.fn()}
            onOpenSettings={vi.fn()}
            recordKind="session"
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await act(async () => undefined);
    expect(useNotificationStore.getState().notifications).toEqual([]);

    startSyncMock.mockRejectedValueOnce(new Error("RPC unreachable"));
    fireEvent.click(screen.getByRole("button", { name: "Sync" }));

    await waitFor(() =>
      expect(useNotificationStore.getState().notifications[0]).toMatchObject({
        tone: "error",
        message: "RPC unreachable",
      }),
    );
  });
});

function renderConversationsPage(
  recordKind: "session" | "web",
  options: {
    navigationTarget?: ConversationNavigationTarget | null;
    onNavigationTargetConsumed?: (nonce: string) => void;
  } = {},
) {
  return render(
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider>
        <ConversationsPage
          appShortcuts={[]}
          navigationTarget={options.navigationTarget}
          onManualOpen={vi.fn()}
          onNavigationTargetConsumed={options.onNavigationTargetConsumed}
          onOpenSettings={vi.fn()}
          recordKind={recordKind}
        />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function searchScope(query: string, contentTypes: string[]) {
  return {
    adapter_id: null,
    card_kinds: contentTypes.filter((kind) => kind !== "prompt"),
    content_types: contentTypes,
    include_cards: true,
    include_prompts:
      contentTypes.length === 0 || contentTypes.includes("prompt"),
    limit: 50,
    offset: 0,
    project_path: null,
    query,
    record_kind: "session" as const,
    semantic_roles: [],
    source_id: null,
    since: null,
    timeline: false,
    until: null,
  };
}

function searchHit(id: string, cardType: string, snippet: string) {
  return {
    block_id: id,
    card_type: cardType,
    part_id: `${id}-part`,
    turn_index: 0,
    prompt_title: `${snippet} question`,
    score: 100,
    session: conversationSession,
    snippet,
    turn_id: `${id}-turn`,
  };
}

const conversationAdapter: ConversationAdapter = {
  capabilities: ["probe", "read_session"],
  content_hash: "adapter-hash",
  created_at: "2026-06-15T00:00:00Z",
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
  updated_at: "2026-06-15T00:00:00Z",
  version: "0.1.0",
};

const conversationSession: ConversationSessionListItem = {
  adapter_id: "codex",
  created_at: "2026-06-15T00:00:00Z",
  external_id: "session-export-target",
  id: "session-export-target",
  imported_at: "2026-06-15T00:00:00Z",
  missing: false,
  project_path: "/Users/util6/code-space/assetiweave",
  source_id: "codex-live",
  title: "Export target",
  turn_count: 1,
};

const webConversationAdapter: ConversationAdapter = {
  ...conversationAdapter,
  capabilities: ["probe", "read_session", "web_records"],
  id: "chatgpt-web",
  name: "ChatGPT Web",
};

const webConversationSession: ConversationSessionListItem = {
  ...conversationSession,
  adapter_id: "chatgpt-web",
  id: "web-session-target",
  project_path: null,
  source_id: "chatgpt-web-export",
  title: "Web target",
};

const conversationSessionDetail: ConversationSessionDetail = {
  session: conversationSession,
  turns: [
    {
      parts: [
        {
          id: "part-export-target-answer",
          kind: "text",
          content_card: {
            schema_version: 1,
            kind: "answer",
            renderer: "markdown",
          },
          part_index: 0,
          role: "assistant",
          text: "Export-ready answer.",
          turn_id: "turn-export-target",
        },
      ],
      turn: {
        id: "turn-export-target",
        imported_at: "2026-06-15T00:00:00Z",
        session_id: "session-export-target",
        started_at: "2026-06-15T00:00:00Z",
        title: "Export turn",
        turn_index: 0,
        prompt: "Can this be exported?",
      },
      projected_content_nodes: [
        {
          node_id: "part-export-target-answer-node-0",
          locator: {
            turn_id: "turn-export-target",
            part_id: "part-export-target-answer",
            node_order: 0,
          },
          turn_id: "turn-export-target",
          part_id: "part-export-target-answer",
          turn_order: 0,
          part_order: 0,
          node_order: 0,
          node_type: "answer",
          semantic_role: "answer",
          renderer: "markdown",
          role: "assistant",
          content: "Export-ready answer.",
          language: null,
          cwd: null,
          status: null,
          exit_code: null,
          source_execution_id: null,
          command_label: null,
          translated_content: null,
          legacy_anchor_ids: [],
        },
      ],
    },
  ],
};

const secondConversationSession: ConversationSessionListItem = {
  ...conversationSession,
  id: "session-second-target",
  title: "Second target",
};

const secondConversationSessionDetail: ConversationSessionDetail = {
  session: secondConversationSession,
  turns: conversationSessionDetail.turns.map((turnDetail) => ({
    ...turnDetail,
    parts: turnDetail.parts.map((part) => ({
      ...part,
      id: "part-second-target-answer",
      text: "Second answer.",
      turn_id: "turn-second-target",
    })),
    turn: {
      ...turnDetail.turn,
      id: "turn-second-target",
      session_id: "session-second-target",
      title: "Second turn",
      prompt: "What is the second session?",
    },
  })),
};
