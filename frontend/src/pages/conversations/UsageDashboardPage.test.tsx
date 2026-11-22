// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UsageDashboardPage } from "./UsageDashboardPage";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import type { TaskView } from "../../types/taskCenter";
import type { UsageDashboardDto } from "../../types/usage";

/**
 * 该测试聚焦看板与工具栏、任务失效中心、对话同步之间的契约：
 * 首次查询、同步终态自动刷新（含突发合并）、空态引导、文案口径。
 * 工具栏自身交互由 usageComponents.test.tsx 覆盖，这里用轻量替身暴露回调。
 */
vi.mock("../../components/conversations/usage/UsageToolbar", () => ({
  UsageToolbar: (props: {
    refreshing: boolean;
    onInstanceChange: (id: string) => void;
    onProjectChange: (path: string) => void;
    onRefresh: () => void;
  }) => (
    <div>
      <span data-testid="refreshing">{String(props.refreshing)}</span>
      <button onClick={() => props.onInstanceChange("src-1")} type="button">
        选择实例
      </button>
      <button onClick={() => props.onProjectChange("proj-1")} type="button">
        选择项目
      </button>
      <button onClick={() => props.onRefresh()} type="button">
        刷新数据
      </button>
    </div>
  ),
}));

const dashboardMock = vi.hoisted(() => vi.fn());
const syncMock = vi.hoisted(() => vi.fn());

vi.mock("../../services/usage", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/usage")>();
  return {
    ...actual,
    getConversationUsageDashboard: dashboardMock,
  };
});

vi.mock("../../services/conversations", () => ({
  syncConversations: syncMock,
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
  beforeEach(() => {
    dashboardMock.mockReset();
    syncMock.mockReset();
    dashboardMock.mockResolvedValue(buildDashboard());
    syncMock.mockResolvedValue({ id: "task-conversation-sync" });
  });

  afterEach(() => {
    cleanup();
  });

  it("首次渲染调用看板查询并按 DTO 渲染", async () => {
    render(<UsageDashboardPage />);

    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(1));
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

  it("空数据展示引导卡，点击「立即同步对话」触发增量同步并刷新", async () => {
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

    expect(screen.getByText(/用量随对话同步自动采集/)).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "立即同步对话" }));

    await waitFor(() =>
      expect(syncMock).toHaveBeenCalledWith({ mode: "incremental" }),
    );
    await waitFor(() => expect(dashboardMock).toHaveBeenCalledTimes(2));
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
});
