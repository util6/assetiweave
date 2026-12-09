// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { UsageDashboardPage } from "./UsageDashboardPage";
import { ConversationSyncProvider } from "../../app/backgroundTasks/ConversationSyncProvider";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import type { TaskView } from "../../types/taskCenter";
import type { UsageDashboardDto } from "../../types/usage";

/**
 * 该测试聚焦看板与工具栏、任务失效中心、对话同步之间的契约：
 * 首次查询、同步终态自动刷新（含突发合并）、空态引导、文案口径。
 * 工具栏自身交互由 usageComponents.test.tsx 覆盖，这里用轻量替身暴露回调。
 */
vi.mock("../../components/conversations/usage/UsageToolbar", () => ({
  UsageToolbar: (props: {
    timeRange: string;
    refreshing: boolean;
    syncing?: boolean;
    onInstanceChange: (id: string) => void;
    onProjectChange: (path: string) => void;
    onRefresh: () => void;
    onSync?: () => void;
  }) => (
    <div>
      <span data-testid="time-range">{props.timeRange}</span>
      <span data-testid="refreshing">{String(props.refreshing)}</span>
      <span data-testid="syncing">{String(Boolean(props.syncing))}</span>
      <button onClick={() => props.onInstanceChange("src-1")} type="button">
        选择实例
      </button>
      <button onClick={() => props.onProjectChange("proj-1")} type="button">
        选择项目
      </button>
      <button onClick={() => props.onRefresh()} type="button">
        刷新数据
      </button>
      {props.onSync ? (
        <button
          disabled={Boolean(props.syncing)}
          onClick={() => props.onSync?.()}
          type="button"
        >
          {props.syncing ? "正在同步..." : "同步对话"}
        </button>
      ) : null}
    </div>
  ),
}));

const dashboardMock = vi.hoisted(() => vi.fn());
const syncMock = vi.hoisted(() => vi.fn());
const listSyncTasksMock = vi.hoisted(() => vi.fn());
const subscribeSyncTasksMock = vi.hoisted(() => vi.fn());
const cancelSyncMock = vi.hoisted(() => vi.fn());

vi.mock("../../services/usage", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/usage")>();
  return {
    ...actual,
    getConversationUsageDashboard: dashboardMock,
  };
});

vi.mock("../../services/conversations", () => ({
  syncConversations: syncMock,
  listConversationSyncTasks: listSyncTasksMock,
  subscribeConversationSyncTasks: subscribeSyncTasksMock,
  cancelConversationSync: cancelSyncMock,
}));

function buildDashboard(
  overrides: Partial<UsageDashboardDto> = {},
): UsageDashboardDto {
  return {
    hero: {
      totalTokens: 1_000_000,
      totalInputTokens: 800_000,
      totalOutputTokens: 200_000,
      cacheReadTokens: 500_000,
      cacheWriteTokens: 0,
      reasoningTokens: 0,
      requestsCount: 42,
      costsByCurrency: [{ currency: "CNY", amount: 1.5 }],
      costCoveredTokens: 1_000_000,
      costCoverageRatio: 1,
      costCoveredRequests: 42,
    },
    dailyTrend: [],
    models: [
      {
        model: "gpt-5.0-turbo",
        provider: "openai",
        requestsCount: 42,
        totalTokens: 1_000_000,
        inputTokens: 800_000,
        outputTokens: 200_000,
        reasoningTokens: 0,
        cacheTokens: 500_000,
        cost: 1.5,
        currency: "CNY",
        costBasis: "official",
      },
    ],
    sources: [],
    projects: [],
    dates: [],
    ...overrides,
  };
}

function buildSyncTask(overrides: Partial<TaskView> = {}): TaskView {
  return {
    id: "task-conversation-sync",
    kind: "ConversationSync",
    category: "conversation/sync",
    title: "完整同步",
    state: "succeeded",
    outcome: "success",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: false, retryable: false, clearable: true },
    revision: 1,
    ...overrides,
  };
}

describe("UsageDashboardPage", () => {
  let testQueryClient: QueryClient;

  /** 看板已迁入 TanStack Query：统一包一层独立客户端，模拟真实的跨路由缓存。 */
  function render(ui: ReactElement) {
    return rtlRender(
      <QueryClientProvider client={testQueryClient}>{ui}</QueryClientProvider>,
    );
  }

  beforeEach(() => {
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    testQueryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    dashboardMock.mockReset();
    syncMock.mockReset();
    listSyncTasksMock.mockReset().mockResolvedValue([]);
    subscribeSyncTasksMock.mockReset().mockResolvedValue(vi.fn());
    cancelSyncMock.mockReset();
    dashboardMock.mockResolvedValue(buildDashboard());
    syncMock.mockResolvedValue({ id: "task-conversation-sync" });
  });

  afterEach(() => {
    cleanup();
    testQueryClient.clear();
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
  });

  it("首次渲染默认按近 7 天查询看板并按 DTO 渲染", async () => {
    render(<UsageDashboardPage />);

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));
    expect(dashboardMock.mock.calls[0][0]).toMatchObject({
      timeRange: "last_7_days",
    });
    expect(screen.getByTestId("time-range").textContent).toBe("last_7_days");
    expect(await screen.findByText("100.0 万")).toBeDefined();
    expect(screen.getAllByText("42").length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText(/扫描/)).toBeNull();
  });

  it("工具栏刷新只重新查询看板，不触发扫描", async () => {
    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "刷新数据" }));

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
    expect(syncMock).not.toHaveBeenCalled();
  });

  it("实例与项目筛选变化后按对应过滤条件重新查询", async () => {
    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "选择实例" }));
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
    expect(dashboardMock.mock.calls[1][0]).toMatchObject({ sourceId: "src-1" });

    fireEvent.click(screen.getByRole("button", { name: "选择项目" }));
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(3));
    expect(dashboardMock.mock.calls[2][0]).toMatchObject({
      sourceId: "src-1",
      projectPath: "proj-1",
    });
  });

  it("切回看板时命中缓存：不闪骨架屏、不重复请求，并保留上次筛选口径", async () => {
    const view = render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "选择实例" }));
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));

    view.unmount();

    render(<UsageDashboardPage />);
    expect(await screen.findByText("100.0 万")).toBeDefined();
    expect(screen.queryByRole("status")).toBeNull();
    // 缓存命中：切回来不再发出第三次请求，筛选口径仍是上次的 src-1
    expect(dashboardMock).toHaveBeenCalledTimes(2);
    expect(dashboardMock.mock.calls[1][0]).toMatchObject({ sourceId: "src-1" });
  });

  it("conversation/sync 终态触发一次重新查询，并合并突发终态", async () => {
    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    await act(async () => {
      await taskInvalidationRegistry.trigger(buildSyncTask(), {} as never);
      await taskInvalidationRegistry.trigger(
        buildSyncTask({ id: "task-conversation-sync-2", revision: 2 }),
        {} as never,
      );
    });

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
    expect(syncMock).not.toHaveBeenCalled();
  });

  it("空数据直接展示看板内容不拦截，点击工具栏「同步对话」触发全量会话同步并刷新", async () => {
    dashboardMock.mockResolvedValue(
      buildDashboard({
        hero: {
          totalTokens: 0,
          totalInputTokens: 0,
          totalOutputTokens: 0,
          cacheReadTokens: 0,
          cacheWriteTokens: 0,
          reasoningTokens: 0,
          requestsCount: 0,
          costsByCurrency: [],
          costCoveredTokens: 0,
          costCoverageRatio: 0,
          costCoveredRequests: 0,
        },
        models: [],
      }),
    );

    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    // 空数据时直接展示完整看板区域（Hero / 趋势空卡 / 明细表），不再用引导卡遮挡。
    expect(screen.queryByText(/用量随对话同步自动采集/)).toBeNull();
    expect(
      (await screen.findAllByText("合计 Tokens")).length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("暂无每日用量趋势数据")).toBeDefined();
    expect(screen.getByText("暂无模型用量记录")).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() =>
      expect(syncMock).toHaveBeenCalledWith({
        dry_run: false,
        record_kind: "session",
        mode: "full",
      }),
    );
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
  });

  it("有数据时点击工具栏「同步对话」触发增量会话同步", async () => {
    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() =>
      expect(syncMock).toHaveBeenCalledWith({
        dry_run: false,
        record_kind: "session",
        mode: "incremental",
      }),
    );
  });

  it("接入 ConversationSyncProvider 时跟踪同步运行态并在完成后刷新看板", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    let listener: ((snapshot: unknown) => void) | undefined;
    subscribeSyncTasksMock.mockImplementation(
      async (cb: (snapshot: unknown) => void) => {
        listener = cb;
        return vi.fn();
      },
    );
    const runningSnapshot = {
      id: "sync-run-1",
      status: "running",
      source_id: null,
      adapter_id: null,
      record_kind: "session",
      mode: "incremental",
      dry_run: false,
      started_at: "2026-11-23T09:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    };
    syncMock.mockResolvedValue(runningSnapshot);

    render(
      <QueryClientProvider client={queryClient}>
        <ConversationSyncProvider>
          <UsageDashboardPage />
        </ConversationSyncProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() =>
      expect(screen.getByTestId("syncing").textContent).toBe("true"),
    );
    // 任务仍在 running 时不提前刷新看板
    expect(dashboardMock).toHaveBeenCalledTimes(1);

    await act(async () => {
      listener?.({
        ...runningSnapshot,
        status: "completed",
        finished_at: "2026-11-23T09:00:05Z",
      });
    });

    await waitFor(() =>
      expect(screen.getByTestId("syncing").textContent).toBe("false"),
    );
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
    queryClient.clear();
  });

  it("不再出现增量扫描 / 全量重扫 / 已入库条事件等扫描口径文案", async () => {
    render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    expect(screen.queryByText("增量扫描")).toBeNull();
    expect(screen.queryByText("全量重扫")).toBeNull();
    expect(screen.queryByText(/已扫描/)).toBeNull();
    expect(screen.queryByText(/已入库/)).toBeNull();
    expect(screen.queryByText(/条事件/)).toBeNull();
  });

  it("传入 onBack 时点击头部「返回」按钮触发回调", async () => {
    const onBack = vi.fn();
    render(<UsageDashboardPage onBack={onBack} />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("首屏加载失败时不渲染顶部错误横幅，路由到右上角通知并渲染标准 EmptyState 重试", async () => {
    dashboardMock
      .mockRejectedValueOnce(new Error("统计服务不可用"))
      .mockResolvedValueOnce(buildDashboard());

    const { container } = render(<UsageDashboardPage />);

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));
    expect(await screen.findByText("用量数据加载失败")).toBeDefined();
    expect(container.querySelector("[class*='destructive']")).toBeNull();
    expect(screen.queryByText("统计服务不可用")).toBeNull();

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "统计服务不可用",
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "重试加载" }));
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
    expect(await screen.findByText("100.0 万")).toBeDefined();
  });

  it("同步提交报错走右上角通知，后台同步 failed 终态不重复发送右上角错误且页面内无任何错误横幅", async () => {
    const { container } = render(<UsageDashboardPage />);
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    syncMock.mockRejectedValueOnce(new Error("同步通道异常"));
    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "同步通道异常",
      });
    });
    expect(container.querySelector("[class*='destructive']")).toBeNull();
    expect(screen.queryByText("同步通道异常")).toBeNull();

    syncMock.mockResolvedValueOnce({
      id: "sync-fail",
      status: "failed",
      error: { message: "后台同步失败" },
    });
    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() => {
      expect(syncMock).toHaveBeenCalledTimes(2);
      expect(screen.getByTestId("syncing").textContent).toBe("false");
    });
    expect(useNotificationStore.getState().notifications).toEqual([]);
    expect(screen.queryByText("后台同步失败")).toBeNull();
  });

  it("接入 ConversationSyncProvider 时后台 syncTask failed 不重复广播右上角错误，startSync 拒绝仍广播错误", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    let listener: ((snapshot: unknown) => void) | undefined;
    subscribeSyncTasksMock.mockImplementation(
      async (cb: (snapshot: unknown) => void) => {
        listener = cb;
        return vi.fn();
      },
    );
    const runningSnapshot = {
      id: "sync-run-fail",
      status: "running",
      source_id: null,
      adapter_id: null,
      record_kind: "session",
      mode: "incremental",
      dry_run: false,
      started_at: "2026-11-23T09:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    };
    syncMock.mockResolvedValueOnce(runningSnapshot);

    rtlRender(
      <QueryClientProvider client={queryClient}>
        <ConversationSyncProvider>
          <UsageDashboardPage />
        </ConversationSyncProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));
    await waitFor(() =>
      expect(screen.getByTestId("syncing").textContent).toBe("true"),
    );

    await act(async () => {
      listener?.({
        ...runningSnapshot,
        status: "failed",
        finished_at: "2026-11-23T09:00:05Z",
        error: { message: "后台同步失败" },
      });
    });

    await waitFor(() =>
      expect(screen.getByTestId("syncing").textContent).toBe("false"),
    );
    expect(useNotificationStore.getState().notifications).toEqual([]);
    expect(dashboardMock).toHaveBeenCalledTimes(1);

    syncMock.mockRejectedValueOnce(new Error("提交同步失败"));
    fireEvent.click(screen.getByRole("button", { name: "同步对话" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "提交同步失败",
      });
    });

    queryClient.clear();
  });
});
