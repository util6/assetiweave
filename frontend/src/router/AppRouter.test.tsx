/* @vitest-environment jsdom */

import {
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactElement, ReactNode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n/I18nProvider";
import { useTurnJumpStore } from "../app/turnJump";
import { AppRouter } from "./AppRouter";
import type { SkillBackupTaskSnapshot } from "../services/catalog";
import { useNotificationStore } from "../store/notifications/notificationStore";
import { resetWorkspaceUiStores } from "../store/ui/resetWorkspaceUiStores";
import { useConversationUiStore } from "../store/ui/conversationUiStore";

const saveNavigationModelMock = vi.hoisted(() => vi.fn());
const createAppRouterSpy = vi.hoisted(() => vi.fn());
const memoryMountCount = vi.hoisted(() => ({ value: 0 }));
const refreshOverviewMock = vi.hoisted(() => vi.fn(async () => undefined));
const skillBackupTaskFixture = vi.hoisted(() => ({
  current: null as SkillBackupTaskSnapshot | null,
}));

vi.mock("./createAppRouter", async () => {
  const actual =
    await vi.importActual<typeof import("./createAppRouter")>(
      "./createAppRouter",
    );
  return {
    ...actual,
    createAppRouter: (
      initialPath?: string,
      context?: Parameters<typeof actual.createAppRouter>[1],
    ) => {
      createAppRouterSpy(initialPath, context);
      return actual.createAppRouter(initialPath, context);
    },
  };
});

vi.mock("../hooks/catalog/useCatalogController", async () => {
  const React = await vi.importActual<typeof import("react")>("react");
  const { navigationModel } =
    await vi.importActual<typeof import("./menu")>("./menu");
  return {
    useCatalogController: () => {
      const [model, setModel] = React.useState({
        ...navigationModel,
        activeHeaderTabId: "memory",
        activeSubNavId: "recent",
      });
      return {
        appShortcuts: [],
        applyGroupExclusiveMount: vi.fn(),
        applyAssetUpdate: vi.fn(),
        assetMountStatuses: [],
        assets: [],
        error: null,
        expandedIds: new Set<string>(),
        loading: false,
        navigationModel: model,
        profiles: [],
        refreshMountStatus: vi.fn(),
        refreshOverview: refreshOverviewMock,
        refreshProfiles: vi.fn(),
        refreshingMountStatus: false,
        removeAsset: vi.fn(),
        revealPath: vi.fn(),
        saveAppShortcuts: vi.fn(),
        saveNavigationModel: async (nextModel: typeof model) => {
          saveNavigationModelMock(nextModel);
          setModel(nextModel);
          return nextModel;
        },
        setGroupMountProfile: vi.fn(),
        setMountProfiles: vi.fn(),
        sources: [],
        toggleAsset: vi.fn(),
        toggleMountProfile: vi.fn(),
      };
    },
  };
});

vi.mock("../layouts/app/AppLayout", () => ({
  AppLayout: ({
    children,
    navigationModel,
    onHeaderTabSelect,
  }: {
    children: ReactNode;
    navigationModel: {
      headerTabs: { id: string; label: string; enabled: boolean }[];
    };
    onHeaderTabSelect?: (tab: {
      id: string;
      label: string;
      enabled: boolean;
    }) => void;
  }) => (
    <main>
      <nav>
        {navigationModel.headerTabs.map((tab) => (
          <button
            key={tab.id}
            onClick={() => onHeaderTabSelect?.(tab)}
            type="button"
          >
            Tab {tab.id}
          </button>
        ))}
      </nav>
      {children}
    </main>
  ),
}));

vi.mock("../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({ tasks: [] }),
}));

vi.mock("../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({ task: null }),
}));

vi.mock("../app/backgroundTasks/SkillBackupProvider", () => ({
  useSkillBackup: () => ({ task: skillBackupTaskFixture.current }),
}));

vi.mock("../app/backgroundTasks/MemoryTaskProvider", () => ({
  useMemoryTasks: () => ({ tasks: [], publicTasks: [] }),
}));

vi.mock("../app/updates/AppUpdateDialog", () => ({
  AppUpdateDialog: () => null,
}));

vi.mock("../pages/memory/MemoryPage", async () => {
  const React = await vi.importActual<typeof import("react")>("react");
  const { WorkspaceContext } =
    await vi.importActual<typeof import("./WorkspaceContext")>(
      "./WorkspaceContext",
    );
  return {
    MemoryPage: ({
      activeSubNavId,
      onNavigate,
    }: {
      activeSubNavId?: string;
      onNavigate?: (target: Record<string, unknown>) => void;
    }) => {
      const workspace = React.useContext(WorkspaceContext);
      React.useEffect(() => {
        memoryMountCount.value += 1;
      }, []);
      return (
        <div>
          <output data-testid="memory-subnav">
            {activeSubNavId ?? "none"}
          </output>
          <button
            onClick={() =>
              onNavigate?.({
                block_id: "web-block-1",
                turn_id: "web-turn-1",
                record_kind: "web",
                session_id: "web-session-1",
              })
            }
            type="button"
          >
            Open web evidence
          </button>
          <button onClick={() => workspace?.onManualOpen()} type="button">
            Open manual
          </button>
          <button
            onClick={() =>
              workspace?.navigateToWorkspaceRoute({
                headerTabId: "conversations",
                subNavId: "web-records",
              })
            }
            type="button"
          >
            Go web records
          </button>
          <button
            onClick={() =>
              workspace?.navigateToWorkspaceRoute({
                headerTabId: "memory",
                subNavId: "recall",
              })
            }
            type="button"
          >
            Go memory recall
          </button>
        </div>
      );
    },
  };
});

vi.mock("../manuals/ManualPage", () => ({
  ManualPage: ({ onBack }: { onBack: () => void }) => (
    <article>
      <button onClick={onBack} type="button">
        返回页面
      </button>
    </article>
  ),
}));

vi.mock("../pages/conversations/ConversationsPage", async () => {
  const { useRouterState } = await vi.importActual<
    typeof import("@tanstack/react-router")
  >("@tanstack/react-router");
  return {
    ConversationsPage: ({
      activeSubNavId,
      onReturnToMemory,
      recordKind,
    }: {
      activeSubNavId?: string;
      onReturnToMemory?: (subNavId: "recent" | "recall") => void;
      recordKind: "session" | "web";
    }) => {
      const pathname = useRouterState({
        select: (state) => state.location.pathname,
      });
      const activeTx = useTurnJumpStore((state) => state.activeTx);
      const txTarget =
        activeTx &&
        activeTx.request.recordKind === recordKind &&
        (activeTx.status === "pending" || activeTx.status === "loading_session")
          ? activeTx
          : null;
      const turnLabel = txTarget?.request.turn
        ? txTarget.request.turn.kind === "turn-id"
          ? txTarget.request.turn.turnId
          : txTarget.request.turn.kind === "turn-number"
            ? String(txTarget.request.turn.turnNumber)
            : String(txTarget.request.turn.turnIndex)
        : "undefined";
      const blockLabel =
        txTarget?.request.block?.kind === "block-id"
          ? txTarget.request.block.blockId
          : txTarget?.request.block?.kind === "prompt"
            ? "prompt"
            : "undefined";
      return (
        <div>
          <output data-testid="conversation-target">
            {txTarget
              ? `${recordKind}:${txTarget.request.sessionId}:${turnLabel}:${blockLabel}`
              : "none"}
          </output>
          <output data-testid="conversation-subnav">
            {activeSubNavId ?? "none"}
          </output>
          <output data-testid="conversation-path">{pathname}</output>
          <output data-testid="conversation-origin">
            {txTarget?.request.returnOrigin
              ? txTarget.request.returnOrigin.kind === "memory"
                ? `${txTarget.request.returnOrigin.kind}:${txTarget.request.returnOrigin.subNavId}`
                : txTarget.request.returnOrigin.kind
              : "none"}
          </output>
          {txTarget ? (
            <button
              onClick={() =>
                useTurnJumpStore.getState().settleJump(txTarget.txId, {
                  sessionId: txTarget.request.sessionId,
                  turnId: turnLabel,
                  blockId: blockLabel,
                  cardType: null,
                })
              }
              type="button"
            >
              Consume target
            </button>
          ) : null}
          <button onClick={() => onReturnToMemory?.("recent")} type="button">
            Return to memory recent
          </button>
          <button onClick={() => onReturnToMemory?.("recall")} type="button">
            Return to memory recall
          </button>
        </div>
      );
    },
  };
});

let testQueryClient: QueryClient;

/** 路由上下文需要 QueryClient 才能预热目标页数据。 */
function render(ui: ReactElement) {
  testQueryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return rtlRender(
    <QueryClientProvider client={testQueryClient}>{ui}</QueryClientProvider>,
  );
}

beforeEach(() => {
  useNotificationStore.getState().clear();
  skillBackupTaskFixture.current = null;
  refreshOverviewMock.mockReset().mockResolvedValue(undefined);
  resetWorkspaceUiStores();
});

afterEach(() => {
  cleanup();
  testQueryClient?.clear();
  useNotificationStore.getState().clear();
  skillBackupTaskFixture.current = null;
  resetWorkspaceUiStores();
  vi.clearAllMocks();
});

describe("AppRouter hover preheat wiring", () => {
  it("injects the query client into the router context", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );
    await screen.findByRole(
      "button",
      { name: "Open web evidence" },
      { timeout: 3000 },
    );

    const calls = createAppRouterSpy.mock.calls;
    const [, context] = (calls[calls.length - 1] ?? []) as [
      string,
      { queryClient: QueryClient } | undefined,
    ];
    expect(context?.queryClient).toBe(testQueryClient);
  });
});

describe("AppRouter Memory evidence navigation", () => {
  it("switches to Web Records and clears the target only after its nonce is consumed", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Open web evidence" }),
    );

    await waitFor(() => {
      expect(saveNavigationModelMock).toHaveBeenCalledWith(
        expect.objectContaining({
          activeHeaderTabId: "conversations",
          activeSubNavId: "web-records",
        }),
      );
    });
    expect((await screen.findByTestId("conversation-target")).textContent).toBe(
      "web:web-session-1:web-turn-1:web-block-1",
    );

    fireEvent.click(screen.getByRole("button", { name: "Consume target" }));
    await waitFor(() => {
      expect(screen.getByTestId("conversation-target").textContent).toBe(
        "none",
      );
    });
  });
});

describe("AppRouter manual overlay", () => {
  it("keeps the workspace route tree mounted while the manual page is open", async () => {
    memoryMountCount.value = 0;
    const { container } = render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    const evidenceButton = await screen.findByRole("button", {
      name: "Open web evidence",
    });
    expect(memoryMountCount.value).toBe(1);

    fireEvent.click(screen.getByRole("button", { name: "Open manual" }));
    const backButton = await screen.findByRole("button", { name: "返回页面" });

    // 打开手册后，底层路由树仍在 DOM 中，只是被 aria-hidden 隐藏
    expect(memoryMountCount.value).toBe(1);
    const hiddenLayer = container.querySelector("[aria-hidden='true']");
    expect(hiddenLayer).not.toBeNull();
    expect(hiddenLayer?.contains(evidenceButton)).toBe(true);
    expect(
      screen.queryByRole("button", { name: "Open web evidence" }),
    ).toBeNull();

    fireEvent.click(backButton);

    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "返回页面" })).toBeNull();
    });

    // 返回后底层页面仍是同一个实例，未被卸载重建
    expect(memoryMountCount.value).toBe(1);
    expect(screen.getByRole("button", { name: "Open web evidence" })).toBe(
      evidenceButton,
    );
    expect(container.querySelector("[aria-hidden='true']")).toBeNull();
  });

  it("scrolls to top when opening the manual and restores prior scroll position on return", async () => {
    const scrollToSpy = vi.fn();
    Object.defineProperty(window, "scrollY", {
      configurable: true,
      value: 420,
    });
    window.scrollTo = scrollToSpy;

    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    await screen.findByRole(
      "button",
      { name: "Open web evidence" },
      { timeout: 3000 },
    );
    fireEvent.click(screen.getByRole("button", { name: "Open manual" }));
    expect(scrollToSpy).toHaveBeenCalledWith({ top: 0 });

    const backButton = await screen.findByRole("button", { name: "返回页面" });
    fireEvent.click(backButton);

    await waitFor(() => {
      expect(scrollToSpy).toHaveBeenLastCalledWith({ top: 420 });
    });
  });
});

describe("AppRouter unified workspace navigation", () => {
  it("navigateToWorkspaceRoute syncs route, sub-nav highlight, and persisted model", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Go web records" }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("conversation-path").textContent).toBe(
        "/conversations/web-records",
      );
    });
    expect(screen.getByTestId("conversation-subnav").textContent).toBe(
      "web-records",
    );
    expect(saveNavigationModelMock).toHaveBeenCalledWith(
      expect.objectContaining({
        activeHeaderTabId: "conversations",
        activeSubNavId: "web-records",
      }),
    );
  });
});

describe("AppRouter memory return origin", () => {
  it("records memory.recent as the return origin", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Open web evidence" }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("conversation-origin").textContent).toBe(
        "memory:recent",
      );
    });
  });

  it("records memory.recall as the return origin", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Go memory recall" }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("memory-subnav").textContent).toBe("recall");
    });
    fireEvent.click(
      await screen.findByRole("button", { name: "Open web evidence" }),
    );

    await waitFor(() => {
      expect(screen.getByTestId("conversation-origin").textContent).toBe(
        "memory:recall",
      );
    });
  });
});

describe("AppRouter memory return navigation", () => {
  it("returns to /memory/recent and syncs the navigation model", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Open web evidence" }),
    );
    const returnButton = await screen.findByRole("button", {
      name: "Return to memory recent",
    });
    saveNavigationModelMock.mockClear();
    fireEvent.click(returnButton);

    await waitFor(() => {
      expect(screen.getByTestId("memory-subnav").textContent).toBe("recent");
    });
    expect(saveNavigationModelMock).toHaveBeenCalledWith(
      expect.objectContaining({
        activeHeaderTabId: "memory",
        activeSubNavId: "recent",
      }),
    );
  });

  it("returns to /memory/recall when the origin was memory recall", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Go memory recall" }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("memory-subnav").textContent).toBe("recall");
    });
    fireEvent.click(
      await screen.findByRole("button", { name: "Open web evidence" }),
    );
    const returnButton = await screen.findByRole("button", {
      name: "Return to memory recall",
    });
    saveNavigationModelMock.mockClear();
    fireEvent.click(returnButton);

    await waitFor(() => {
      expect(screen.getByTestId("memory-subnav").textContent).toBe("recall");
    });
    expect(saveNavigationModelMock).toHaveBeenCalledWith(
      expect.objectContaining({
        activeHeaderTabId: "memory",
        activeSubNavId: "recall",
      }),
    );
  });
});

describe("AppRouter clears cross-page memory return origins", () => {
  it("drops memory origins but keeps other entries when manually selecting a header tab", async () => {
    useConversationUiStore
      .getState()
      .setReturnStack("session", [
        { kind: "memory", subNavId: "recent" },
        { kind: "browser" },
      ]);
    useConversationUiStore
      .getState()
      .setReturnStack("web", [
        { kind: "memory", subNavId: "recall" },
        { kind: "search-dialog", recordKind: "web", activeHitKey: "hit-1" },
        { kind: "browser" },
      ]);

    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "Tab conversations" }),
    );

    await waitFor(() => {
      expect(
        useConversationUiStore.getState().slices.session.returnStack,
      ).toEqual([{ kind: "browser" }]);
    });
    expect(useConversationUiStore.getState().slices.web.returnStack).toEqual([
      { kind: "search-dialog", recordKind: "web", activeHitKey: "hit-1" },
      { kind: "browser" },
    ]);
  });
});

describe("AppRouter single-track skill backup notifications", () => {
  function makeSkillBackupTask(
    status: SkillBackupTaskSnapshot["status"],
  ): SkillBackupTaskSnapshot {
    return {
      id: "backup-task-1",
      status,
      asset_ids: ["skill-1"],
      total_count: 1,
      completed_count: status === "completed" ? 1 : 0,
      failed_count: status === "failed" ? 1 : 0,
      current_asset_id: status === "running" ? "skill-1" : null,
      started_at: "2026-12-08T10:00:00Z",
      finished_at: status === "running" ? null : "2026-12-08T10:00:05Z",
      assets: [],
      errors: [],
      error:
        status === "failed"
          ? { code: "backup_error", message: "disk full", retryable: false }
          : null,
    };
  }

  it("refreshes catalog overview on terminal backup completion without pushing duplicate top-right notifications", async () => {
    skillBackupTaskFixture.current = makeSkillBackupTask("running");
    const view = render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );
    await screen.findByRole(
      "button",
      { name: "Open web evidence" },
      { timeout: 3000 },
    );

    skillBackupTaskFixture.current = makeSkillBackupTask("completed");
    view.rerender(
      <QueryClientProvider client={testQueryClient}>
        <I18nProvider>
          <AppRouter />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(refreshOverviewMock).toHaveBeenCalledTimes(1));
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("refreshes catalog overview on terminal backup failure without pushing duplicate top-right notifications", async () => {
    skillBackupTaskFixture.current = makeSkillBackupTask("running");
    const view = render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );
    await screen.findByRole(
      "button",
      { name: "Open web evidence" },
      { timeout: 3000 },
    );

    skillBackupTaskFixture.current = makeSkillBackupTask("failed");
    view.rerender(
      <QueryClientProvider client={testQueryClient}>
        <I18nProvider>
          <AppRouter />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(refreshOverviewMock).toHaveBeenCalledTimes(1));
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("reports a top-right error if refreshing overview fails after skill backup completes", async () => {
    refreshOverviewMock.mockRejectedValueOnce(new Error("overview stale"));
    skillBackupTaskFixture.current = makeSkillBackupTask("running");
    const view = render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );
    await screen.findByRole(
      "button",
      { name: "Open web evidence" },
      { timeout: 3000 },
    );

    skillBackupTaskFixture.current = makeSkillBackupTask("completed");
    view.rerender(
      <QueryClientProvider client={testQueryClient}>
        <I18nProvider>
          <AppRouter />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        messageKey: "backup.notification.failed",
        messageParams: { message: "overview stale" },
      });
    });
  });
});
