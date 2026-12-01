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
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n/I18nProvider";
import type { ConversationNavigationTarget } from "./navigationTargets";
import { AppRouter } from "./AppRouter";

const saveNavigationModelMock = vi.hoisted(() => vi.fn());
const createAppRouterSpy = vi.hoisted(() => vi.fn());
const memoryMountCount = vi.hoisted(() => ({ value: 0 }));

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
        activeTenant: { id: "tenant-1", name: "Local", slug: "local" },
        appShortcuts: [],
        applyGroupExclusiveMount: vi.fn(),
        applyAssetUpdate: vi.fn(),
        assetMountStatuses: [],
        assets: [],
        createLocalTenant: vi.fn(),
        dismissNotification: vi.fn(),
        error: null,
        expandedIds: new Set<string>(),
        loading: false,
        navigationModel: model,
        notification: null,
        profiles: [],
        refreshMountStatus: vi.fn(),
        refreshOverview: vi.fn(async () => undefined),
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
        showNotification: vi.fn(),
        sources: [],
        switchActiveTenant: vi.fn(),
        tenantBusy: false,
        tenants: [],
        toggleAsset: vi.fn(),
        toggleMountProfile: vi.fn(),
      };
    },
  };
});

vi.mock("../layouts/app/AppLayout", () => ({
  AppLayout: ({ children }: { children: ReactNode }) => <main>{children}</main>,
}));

vi.mock("../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({ tasks: [] }),
}));

vi.mock("../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({ task: null }),
}));

vi.mock("../app/backgroundTasks/SkillBackupProvider", () => ({
  useSkillBackup: () => ({ task: null }),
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
      onNavigate,
    }: {
      onNavigate?: (target: Record<string, unknown>) => void;
    }) => {
      const workspace = React.useContext(WorkspaceContext);
      React.useEffect(() => {
        memoryMountCount.value += 1;
      }, []);
      return (
        <div>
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

vi.mock("../pages/conversations/ConversationsPage", () => ({
  ConversationsPage: ({
    navigationTarget,
    onNavigationTargetConsumed,
    recordKind,
  }: {
    navigationTarget?: ConversationNavigationTarget | null;
    onNavigationTargetConsumed?: (nonce: string) => void;
    recordKind: "session" | "web";
  }) => (
    <div>
      <output data-testid="conversation-target">
        {navigationTarget
          ? `${recordKind}:${navigationTarget.sessionId}:${navigationTarget.turnId}:${navigationTarget.blockId}`
          : "none"}
      </output>
      {navigationTarget ? (
        <button
          onClick={() => onNavigationTargetConsumed?.(navigationTarget.nonce)}
          type="button"
        >
          Consume target
        </button>
      ) : null}
    </div>
  ),
}));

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

afterEach(() => {
  cleanup();
  testQueryClient?.clear();
  vi.clearAllMocks();
});

describe("AppRouter hover preheat wiring", () => {
  it("injects the query client and a live scope accessor into the router context", async () => {
    render(
      <I18nProvider>
        <AppRouter />
      </I18nProvider>,
    );
    await screen.findByRole("button", { name: "Open web evidence" });

    const calls = createAppRouterSpy.mock.calls;
    const [, context] = (calls[calls.length - 1] ?? []) as [
      string,
      { getQueryScope: () => unknown; queryClient: QueryClient } | undefined,
    ];
    expect(context?.queryClient).toBe(testQueryClient);
    expect(typeof context?.getQueryScope).toBe("function");
    // 没有 QueryScopeProvider 时（测试子集）作用域为 null，loader 会安全跳过预热。
    expect(context?.getQueryScope()).toBeNull();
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

    await screen.findByRole("button", { name: "Open web evidence" });
    fireEvent.click(screen.getByRole("button", { name: "Open manual" }));
    expect(scrollToSpy).toHaveBeenCalledWith({ top: 0 });

    const backButton = await screen.findByRole("button", { name: "返回页面" });
    fireEvent.click(backButton);

    await waitFor(() => {
      expect(scrollToSpy).toHaveBeenLastCalledWith({ top: 420 });
    });
  });
});
