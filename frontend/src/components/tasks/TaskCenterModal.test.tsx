// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { TaskCenterModal } from "./TaskCenterModal";
import type { TaskStageView, TaskView } from "../../types/taskCenter";

const mockCancelTask = vi.hoisted(() => vi.fn());
const mockRetryTask = vi.hoisted(() => vi.fn());
const mockClearTerminal = vi.hoisted(() => vi.fn());
const mockSetSelectedTaskId = vi.hoisted(() => vi.fn());

let mockTasks: TaskView[] = [];
let mockSelectedTaskId: string | null = null;

vi.mock("../../app/backgroundTasks/TaskCenterProvider", () => ({
  useTaskCenter: () => ({
    tasks: mockTasks,
    activeTasks: mockTasks.filter((t) => t.state === "running"),
    terminalTasks: mockTasks.filter(
      (t) =>
        t.state === "succeeded" ||
        t.state === "failed" ||
        t.state === "canceled",
    ),
    selectedTaskId: mockSelectedTaskId,
    setSelectedTaskId: mockSetSelectedTaskId,
    cancelTask: mockCancelTask,
    retryTask: mockRetryTask,
    clearTerminal: mockClearTerminal,
    activeCount: mockTasks.filter((t) => t.state === "running").length,
    failureCount: mockTasks.filter((t) => t.state === "failed").length,
  }),
}));

function stage(
  id: string,
  name: string,
  status: TaskStageView["status"],
  overrides: Partial<TaskStageView> = {},
): TaskStageView {
  return {
    id,
    name,
    status,
    metrics: [],
    failures: [],
    ...overrides,
  };
}

function task(overrides: Partial<TaskView> & { id: string }): TaskView {
  return {
    kind: "Other",
    title: overrides.id,
    state: "running",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: false, retryable: false, clearable: false },
    revision: 1,
    ...overrides,
  };
}

describe("TaskCenterModal", () => {
  const mockOnClose = vi.fn();

  beforeEach(() => {
    vi.stubGlobal("localStorage", {
      getItem: () => "zh",
      setItem: vi.fn(),
    });
    vi.stubGlobal("navigator", {
      language: "zh-CN",
      clipboard: { writeText: vi.fn().mockResolvedValue(undefined) },
    });
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    mockCancelTask.mockReset();
    mockRetryTask.mockReset();
    mockClearTerminal.mockReset();
    mockSetSelectedTaskId.mockReset();
    mockOnClose.mockReset();
    mockSelectedTaskId = null;

    mockTasks = [
      task({
        id: "task-sync-1",
        kind: "ConversationSync",
        title: "会话同步",
        state: "running",
        resource_pool: "sqlite_write",
        started_at: "2026-09-10T03:00:00Z",
        stages: [
          stage("adapter:codex:scan", "[codex] 扫描待更新会话", "succeeded"),
          stage("adapter:codex:sync", "[codex] 解析与同步会话记录", "running", {
            progress: { current: 5, total: 10, note: "50%" },
            current_activities: [
              {
                stage_id: "adapter:codex:sync",
                worker_id: "worker-1",
                operation: "同步会话批次",
                started_at: "2026-09-10T03:00:00Z",
                current: 5,
                total: 10,
              },
            ],
          }),
          stage("adapter:codex:persist", "[codex] 会话事实入库", "pending"),
          stage("adapter:claude:scan", "[claude] 扫描待更新会话", "succeeded"),
          stage(
            "adapter:claude:sync",
            "[claude] 解析与同步会话记录",
            "running",
          ),
          stage("adapter:claude:persist", "[claude] 会话事实入库", "pending"),
          stage("price_usage_models", "补齐新模型参考价", "pending"),
        ],
        metrics: [{ code: "synced_count", value: 5 }],
        capabilities: { cancellable: true, retryable: false, clearable: false },
      }),
      task({
        id: "task-failed-2",
        kind: "Memory",
        title: "会话记忆提取",
        state: "failed",
        outcome: "failure",
        started_at: "2026-09-10T02:00:00Z",
        finished_at: "2026-09-10T02:05:00Z",
        stages: [
          stage("agent_execution", "Agent 执行", "failed", {
            failures: [
              {
                code: "agent_execution_failed",
                message: "模型上下文超长导致执行失败",
                stage: "agent_execution",
                retryable: true,
                timestamp: "2026-09-10T02:05:00Z",
              },
            ],
          }),
        ],
        failures: [
          {
            code: "agent_execution_failed",
            message: "模型上下文超长导致执行失败",
            stage: "agent_execution",
            retryable: true,
            timestamp: "2026-09-10T02:05:00Z",
          },
        ],
        capabilities: { cancellable: false, retryable: true, clearable: true },
        error_summary: "模型执行失败",
      }),
      task({
        id: "task-open-cat-3",
        kind: "Other",
        category: "custom/pipeline-run",
        title: "自定义流水线",
        state: "succeeded",
        outcome: "success",
        started_at: "2026-09-10T04:00:00Z",
        finished_at: "2026-09-10T04:02:00Z",
        stages: [
          stage("step_1", "初始分析", "succeeded"),
          stage("step_2", "可选优化", "skipped"),
        ],
        capabilities: { cancellable: false, retryable: false, clearable: true },
      }),
    ];
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  function renderModal(open = true) {
    return render(
      <I18nProvider>
        <TaskCenterModal onClose={mockOnClose} open={open} />
      </I18nProvider>,
    );
  }

  // ———————————————————— 行为契约 ————————————————————

  it("当 open=false 时不渲染任何内容", () => {
    const { container } = renderModal(false);
    expect(container.firstChild).toBeNull();
  });

  it("当 open=true 时渲染弹窗标题与非空分组，并隐藏空的运行/排队分组", async () => {
    renderModal();

    await waitFor(() => {
      expect(screen.getByText("任务中心")).toBeTruthy();
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("会话同步")).toBeTruthy();
      expect(within(taskList).getByText("会话记忆提取")).toBeTruthy();
      expect(screen.getByTestId("task-group-running")).toBeTruthy();
      expect(screen.queryByTestId("task-group-queued")).toBeNull();
      expect(screen.getByTestId("task-group-finished")).toBeTruthy();
      expect(screen.queryByText("该分组暂无任务")).toBeNull();
    });
  });

  it("存在排队任务时渲染全部三组任务列表", async () => {
    mockTasks = [
      ...mockTasks,
      task({
        id: "task-pending-extra",
        title: "排队中的同步任务",
        state: "pending",
        resourcePool: "sqlite_write",
      }),
    ];
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-group-running")).toBeTruthy();
      expect(screen.getByTestId("task-group-queued")).toBeTruthy();
      expect(screen.getByTestId("task-group-finished")).toBeTruthy();
      expect(
        within(screen.getByTestId("task-group-queued")).getByText(
          "排队中的同步任务",
        ),
      ).toBeTruthy();
    });
  });

  it("点击任务项可切换选中的任务", async () => {
    renderModal();

    const taskList = screen.getByTestId("task-list");
    fireEvent.click(within(taskList).getByText("会话记忆提取"));
    expect(mockSetSelectedTaskId).toHaveBeenCalledWith("task-failed-2");
  });

  it("支持按关键词搜索过滤任务", async () => {
    renderModal();

    fireEvent.change(screen.getByPlaceholderText(/搜索/i), {
      target: { value: "记忆" },
    });

    await waitFor(() => {
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("会话记忆提取")).toBeTruthy();
      expect(within(taskList).queryByText("会话同步")).toBeNull();
    });
  });

  it("支持按适配器分支名搜索任务", async () => {
    renderModal();

    fireEvent.change(screen.getByPlaceholderText(/搜索/i), {
      target: { value: "claude" },
    });

    await waitFor(() => {
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("会话同步")).toBeTruthy();
      expect(within(taskList).queryByText("会话记忆提取")).toBeNull();
    });
  });

  it("左栏分组可折叠", async () => {
    renderModal();

    const toggle = screen.getByTestId("task-group-toggle-finished");
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(toggle.getAttribute("aria-expanded")).toBe("false");
      expect(
        within(screen.getByTestId("task-group-finished")).queryByText(
          "会话记忆提取",
        ),
      ).toBeNull();
    });
  });

  it("支持取消运行中任务", async () => {
    mockCancelTask.mockResolvedValueOnce(true);
    renderModal();

    fireEvent.click(screen.getByRole("button", { name: /取消任务/i }));

    await waitFor(() => {
      expect(mockCancelTask).toHaveBeenCalledWith("task-sync-1");
    });
  });

  it("支持重试失败任务", async () => {
    mockRetryTask.mockResolvedValueOnce(true);
    mockSelectedTaskId = "task-failed-2";
    renderModal();

    fireEvent.click(screen.getByRole("button", { name: /重试任务/i }));

    await waitFor(() => {
      expect(mockRetryTask).toHaveBeenCalledWith("task-failed-2");
    });
  });

  it("「清空已结束」位于刚刚结束组头并调用 clearTerminal", async () => {
    mockClearTerminal.mockResolvedValueOnce(1);
    renderModal();

    const clearBtn = screen.getByTestId("task-clear-terminal");
    expect(
      within(screen.getByTestId("task-group-finished")).getByTestId(
        "task-clear-terminal",
      ),
    ).toBeTruthy();
    fireEvent.click(clearBtn);

    await waitFor(() => {
      expect(mockClearTerminal).toHaveBeenCalled();
    });
  });

  it("全部任务仍活跃时禁用「清空已结束」", async () => {
    mockTasks = [
      task({ id: "task-a", title: "运行中任务", state: "running" }),
      task({ id: "task-b", title: "排队任务", state: "pending" }),
    ];
    renderModal();

    const clearBtn = screen.getByTestId("task-clear-terminal");
    expect((clearBtn as HTMLButtonElement).disabled).toBe(true);
  });

  it("点击关闭按钮调用 onClose 回调", async () => {
    renderModal();

    const closeButtons = screen.getAllByRole("button", { name: "关闭" });
    fireEvent.click(closeButtons[0]);
    expect(mockOnClose).toHaveBeenCalled();
  });

  it("顶栏计数为不可点击的状态摘要，排队与需关注为零时自动隐藏", async () => {
    renderModal();

    const summary = screen.getByTestId("task-status-summary");
    expect(within(summary).getByText("运行中")).toBeTruthy();
    expect(within(summary).queryByText("排队")).toBeNull();
    expect(within(summary).getByText("需关注")).toBeTruthy();
    expect(summary.querySelectorAll("button")).toHaveLength(0);

    cleanup();
    mockTasks = [
      ...mockTasks,
      task({ id: "task-pending-summary", title: "排队任务", state: "pending" }),
    ];
    renderModal();

    const summaryWithQueued = screen.getByTestId("task-status-summary");
    expect(within(summaryWithQueued).getByText("运行中")).toBeTruthy();
    expect(within(summaryWithQueued).getByText("排队")).toBeTruthy();
    expect(within(summaryWithQueued).getByText("需关注")).toBeTruthy();
    expect(summaryWithQueued.querySelectorAll("button")).toHaveLength(0);

    cleanup();
    mockTasks = [
      task({ id: "task-only-done", title: "仅已完成", state: "succeeded" }),
    ];
    renderModal();

    const summaryOnlyDone = screen.getByTestId("task-status-summary");
    expect(within(summaryOnlyDone).getByText("运行中")).toBeTruthy();
    expect(within(summaryOnlyDone).queryByText("排队")).toBeNull();
    expect(within(summaryOnlyDone).queryByText("需关注")).toBeNull();
  });

  it("完美兼容纯 camelCase 格式任务数据与活跃 worker 列表", async () => {
    mockTasks = [
      task({
        id: "task-camel-1",
        kind: "ConversationSync",
        title: "驼峰数据任务",
        state: "running",
        startedAt: "2026-09-10T03:00:00Z",
        stages: [
          stage("stage-camel", "驼峰阶段", "running", {
            progress: { current: 1, total: 2 },
            currentActivities: [
              {
                stageId: "stage-camel",
                workerId: "worker-camel",
                operation: "处理中",
                startedAt: "2026-09-10T03:00:00Z",
                current: 1,
                total: 2,
              },
            ],
          }),
        ],
      }),
    ];
    renderModal();

    await waitFor(() => {
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("驼峰数据任务")).toBeTruthy();
      expect(screen.queryByText(/undefined/)).toBeNull();
    });

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText(/worker-camel/)).toBeTruthy();
    });
  });

  it("即使任务 stages 或 activities 为 null/undefined 也安全降级而不白屏", async () => {
    mockTasks = [
      task({
        id: "task-edge-case",
        title: "边界任务",
        state: "running",
        stages: null as unknown as TaskStageView[],
      }),
    ];
    renderModal();

    await waitFor(() => {
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("边界任务")).toBeTruthy();
      expect(screen.getByTestId("task-lanes-empty")).toBeTruthy();
    });
  });

  it("兼容后端全小写 kind 并渲染阶段 skipped 跳过分组明细", async () => {
    mockSelectedTaskId = "task-lowercase";
    mockTasks = [
      task({
        id: "task-lowercase",
        kind: "conversationsync",
        title: "小写 kind 任务",
        state: "running",
        stages: [
          stage("persist", "入库", "running", {
            skipped: [
              {
                reasonCode: "already_synced",
                reason_code: "already_synced",
                count: 3,
                samples: ["s-1"],
              },
            ],
          }),
        ],
      }),
    ];
    renderModal();

    // 打开检查器查看跳过项分组
    fireEvent.click(screen.getByTestId("task-lane-compact"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText("already_synced")).toBeTruthy();
      expect(within(inspector).getByText("3 项")).toBeTruthy();
    });
  });

  it("区分 pending 排队状态与运行中状态，并展示资源域标签", async () => {
    mockTasks = [
      task({
        id: "task-queued-sqlite",
        title: "排队任务",
        state: "pending",
        resourcePool: "sqlite_write",
      }),
    ];
    renderModal();

    await waitFor(() => {
      expect(
        within(screen.getByTestId("task-group-queued")).getByText("排队任务"),
      ).toBeTruthy();
      expect(screen.queryByTestId("task-detail-meta-row")).toBeNull();
    });

    fireEvent.click(screen.getByTestId("task-detail-toggle-meta"));

    await waitFor(() => {
      expect(
        within(screen.getByTestId("task-detail-meta-row")).getByText(
          "数据库写入",
        ),
      ).toBeTruthy();
    });
  });

  it("将 progress.total === 0 视为确定态 0% 而非不确定态或 NaN", async () => {
    mockTasks = [
      task({
        id: "task-zero-total",
        title: "零总量任务",
        state: "running",
        progress: { current: 0, total: 0 },
      }),
    ];
    renderModal();

    await waitFor(() => {
      const summary = screen.getByTestId("task-detail-summary");
      expect(within(summary).getByText("0%")).toBeTruthy();
      expect(screen.queryByText(/NaN/)).toBeNull();
      expect(within(summary).queryByText("处理中")).toBeNull();
    });
  });

  it("支持短 ID 一键复制完整 ID", async () => {
    mockTasks = [
      task({
        id: "task-very-long-identifier-1234567890",
        title: "长 ID 任务",
        state: "running",
      }),
    ];
    renderModal();

    fireEvent.click(screen.getByTestId("task-detail-toggle-meta"));
    const chip = await screen.findByTestId("task-detail-id-chip");
    fireEvent.click(chip);

    await waitFor(() => {
      expect(navigator.clipboard.writeText).toHaveBeenCalledWith(
        "task-very-long-identifier-1234567890",
      );
      expect(chip.getAttribute("aria-label")).toContain("已复制");
    });
  });

  it("失败任务屏蔽执行结果摘要，只呈现异常信息", async () => {
    mockSelectedTaskId = "task-failed-2";
    mockTasks = [
      task({
        id: "task-failed-2",
        title: "失败任务",
        state: "failed",
        outcome: "failure",
        errorSummary: "模型执行失败",
        resultSummary: "不应展示的结果",
        stages: [],
      }),
    ];
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-detail-diagnostics")).toBeTruthy();
      expect(screen.queryByText("不应展示的结果")).toBeNull();
    });
  });

  it("步骤默认折叠，可手动展开与收起", async () => {
    mockTasks = [
      task({
        id: "task-steps",
        title: "步骤任务",
        state: "running",
        stages: [
          stage("adapter:codex:scan", "扫描", "running", {
            steps: [
              { timestamp: "2026-09-10T03:00:00Z", operation: "start_scan" },
              { timestamp: "2026-09-10T03:00:01Z", operation: "scan_done" },
            ],
          }),
          stage("adapter:claude:scan", "扫描", "running"),
        ],
      }),
    ];
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-adapter:codex"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(
        within(inspector).queryByTestId("stage-steps-list-adapter:codex:scan"),
      ).toBeNull();
    });

    const expandBtn = screen.getByRole("button", {
      name: /查看详细流程（2 个子节点步骤）/,
    });
    fireEvent.click(expandBtn);

    await waitFor(() => {
      expect(
        screen.getByTestId("stage-steps-list-adapter:codex:scan"),
      ).toBeTruthy();
      expect(screen.getByText("start_scan")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: /收起流程明细/ }));
    await waitFor(() => {
      expect(
        screen.queryByTestId("stage-steps-list-adapter:codex:scan"),
      ).toBeNull();
    });
  });

  // ———————————————————— 拓扑与泳道 ————————————————————

  it("多适配器并行任务渲染为泳道，全局收尾渲染为汇合卡", async () => {
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-lane-adapter:codex")).toBeTruthy();
      expect(screen.getByTestId("task-lane-adapter:claude")).toBeTruthy();
      expect(screen.getByTestId("task-lane-merge")).toBeTruthy();
      expect(
        within(screen.getByTestId("task-lane-merge")).getByText(
          "补齐新模型参考价",
        ),
      ).toBeTruthy();
    });
  });

  it("摘要展示分支完成数而非完成阶段数", async () => {
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-detail-branches").textContent).toContain(
        "分支 0/2",
      );
    });
  });

  it("单分支任务退化为紧凑行", async () => {
    mockTasks = [
      task({
        id: "task-single",
        title: "单分支任务",
        state: "running",
        stages: [
          stage("adapter:codex:scan", "扫描", "running"),
          stage("adapter:codex:sync", "同步", "pending"),
        ],
      }),
    ];
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-lane-compact")).toBeTruthy();
      expect(screen.queryByTestId("task-lane-adapter:codex")).toBeNull();
    });
  });

  // ———————————————————— 检查器 ————————————————————

  it("点击分支卡打开覆盖式检查器，Esc 仅关闭检查器而不关闭整个弹窗", async () => {
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-adapter:codex"));

    const inspector = await screen.findByTestId("task-inspector");
    expect(inspector).toBeTruthy();

    fireEvent.keyDown(inspector, { key: "Escape" });

    await waitFor(() => {
      expect(screen.queryByTestId("task-inspector")).toBeNull();
    });
    expect(mockOnClose).not.toHaveBeenCalled();
  });

  it("检查器按分区顺序呈现异常明细与活跃 Workers", async () => {
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-adapter:codex"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText("状态与动作")).toBeTruthy();
      expect(within(inspector).getByText("活跃 Workers")).toBeTruthy();
      expect(within(inspector).getByText("步骤历史")).toBeTruthy();
      expect(within(inspector).getByText("同步会话批次")).toBeTruthy();
    });
  });

  it("阶段失败时检查器呈现异常明细与错误码", async () => {
    mockSelectedTaskId = "task-failed-2";
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-compact"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText("异常明细")).toBeTruthy();
      expect(
        within(inspector).getByText("agent_execution_failed"),
      ).toBeTruthy();
      expect(within(inspector).getByText("可重试")).toBeTruthy();
    });
  });

  it("再次点击同一分支卡可收起检查器", async () => {
    renderModal();

    const lane = screen.getByTestId("task-lane-adapter:codex");
    fireEvent.click(lane);
    await waitFor(() => {
      expect(screen.getByTestId("task-inspector")).toBeTruthy();
    });

    fireEvent.click(lane);
    await waitFor(() => {
      expect(screen.queryByTestId("task-inspector")).toBeNull();
    });
  });

  // ———————————————————— 顶栏收口与无底栏 ————————————————————

  it("移除弹窗底栏，并将资源域槽位与调度说明收口至顶栏", async () => {
    renderModal();

    await waitFor(() => {
      expect(document.querySelector("footer")).toBeNull();
      const pools = screen.getByTestId("task-header-pools");
      expect(within(pools).getByText("资源域槽位")).toBeTruthy();
      expect(within(pools).getByText(/数据库写入/)).toBeTruthy();
      expect(within(pools).getByText("1 运行")).toBeTruthy();
      expect(within(pools).getByText(/同池 FIFO 串行/)).toBeTruthy();
      expect(screen.queryByRole("button", { name: /清空已完成/ })).toBeNull();
    });
  });

  it("有排队任务时顶栏显示运行与排队数而非 misleading 分数", async () => {
    mockTasks = [
      task({
        id: "task-run",
        title: "运行中",
        state: "running",
        resourcePool: "sqlite_write",
      }),
      task({
        id: "task-q1",
        title: "排队 1",
        state: "pending",
        resourcePool: "sqlite_write",
      }),
      task({
        id: "task-q2",
        title: "排队 2",
        state: "pending",
        resourcePool: "sqlite_write",
      }),
    ];
    renderModal();

    await waitFor(() => {
      const pools = screen.getByTestId("task-header-pools");
      expect(within(pools).getByText("1 运行 · 2 排队")).toBeTruthy();
      expect(within(pools).queryByText("1/3")).toBeNull();
    });
  });

  it("终态成功且无 progress.total 时显示 100% 而非处理中不确定态", async () => {
    mockTasks = [
      task({
        id: "task-done-no-total",
        title: "会话记录同步",
        kind: "ConversationSync",
        state: "succeeded",
        outcome: "success",
        progress: null,
        resultSummary: "成功同步 5 个数据源",
        stages: [
          stage("adapter:codex:persist", "codex", "succeeded"),
          stage("adapter:claude:persist", "claude", "succeeded"),
        ],
      }),
    ];
    renderModal();

    await waitFor(() => {
      const summary = screen.getByTestId("task-detail-summary");
      expect(within(summary).getByText("100%")).toBeTruthy();
      expect(within(summary).queryByText("处理中")).toBeNull();
      expect(summary.querySelector('[data-indeterminate="true"]')).toBeNull();
      expect(within(summary).getByText(/分支 2\/2/)).toBeTruthy();
      expect(within(summary).getByText("成功同步 5 个数据源")).toBeTruthy();
    });
  });

  it("摘要次要元数据默认折叠，点击展开按钮可显隐且异常诊断常驻", async () => {
    mockTasks = [
      task({
        id: "task-meta-collapse",
        title: "元数据折叠测试",
        kind: "ConversationSync",
        state: "failed",
        outcome: "failure",
        resourcePool: "sqlite_write",
        errorSummary: "写入失败",
        progress: { current: 1, total: 2 },
        stages: [stage("adapter:codex:sync", "codex", "failed")],
      }),
    ];
    renderModal();

    await waitFor(() => {
      expect(screen.queryByTestId("task-detail-meta-row")).toBeNull();
      expect(screen.getByTestId("task-detail-progress-track")).toBeTruthy();
      expect(screen.getByTestId("task-detail-branches")).toBeTruthy();
      expect(screen.getByTestId("task-detail-diagnostics")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("task-detail-toggle-meta"));

    await waitFor(() => {
      expect(screen.getByTestId("task-detail-meta-row")).toBeTruthy();
      expect(
        within(screen.getByTestId("task-detail-meta-row")).getByText(
          "数据库写入",
        ),
      ).toBeTruthy();
    });
  });

  it("拓扑与现场视图切换嵌入流程栏内，左栏任务行完整展示分类且无悬空分隔符", async () => {
    renderModal();

    await waitFor(() => {
      const flowBar = screen.getByTestId("task-flow-bar");
      expect(within(flowBar).getByText("执行拓扑")).toBeTruthy();
      expect(within(flowBar).getByTestId("task-view-switch")).toBeTruthy();

      const row = screen.getByTestId("task-row-task-sync-1");
      expect(within(row).getByText("全量会话同步")).toBeTruthy();
      expect(row.textContent).not.toContain("•");
    });
  });

  it("左栏三组按规格排序且支持按翻译后的分类名和 metadata.laneLabel 搜索", async () => {
    mockTasks = [
      task({
        id: "run-late",
        title: "后开始的运行任务",
        state: "running",
        startedAt: "2026-09-10T05:00:00Z",
      }),
      task({
        id: "run-early",
        title: "先开始的运行任务",
        state: "running",
        startedAt: "2026-09-10T02:00:00Z",
      }),
      task({
        id: "done-ok-new",
        title: "最新成功任务",
        state: "succeeded",
        outcome: "success",
        finishedAt: "2026-09-10T06:00:00Z",
      }),
      task({
        id: "done-fail-old",
        title: "较早失败任务",
        kind: "memory",
        state: "failed",
        outcome: "failure",
        finishedAt: "2026-09-10T01:00:00Z",
        stages: [
          stage("s1", "分支阶段", "failed", {
            metadata: { groupKey: "custom-g", laneLabel: "特殊泳道名" },
          }),
        ],
      }),
    ];
    renderModal();

    const runningRows = within(
      screen.getByTestId("task-group-running"),
    ).getAllByTestId(/^task-row-(?!progress-rail-)/);
    expect(runningRows.map((el) => el.getAttribute("data-testid"))).toEqual([
      "task-row-run-early",
      "task-row-run-late",
    ]);

    const finishedRows = within(
      screen.getByTestId("task-group-finished"),
    ).getAllByTestId(/^task-row-(?!progress-rail-)/);
    expect(finishedRows.map((el) => el.getAttribute("data-testid"))).toEqual([
      "task-row-done-fail-old",
      "task-row-done-ok-new",
    ]);

    // 按翻译后的分类名搜索
    fireEvent.change(screen.getByPlaceholderText(/搜索/i), {
      target: { value: "记忆生成" },
    });
    await waitFor(() => {
      const list = screen.getByTestId("task-list");
      expect(within(list).getByText("较早失败任务")).toBeTruthy();
      expect(within(list).queryByText("最新成功任务")).toBeNull();
    });

    // 按 metadata.laneLabel 搜索
    fireEvent.change(screen.getByPlaceholderText(/搜索/i), {
      target: { value: "特殊泳道名" },
    });
    await waitFor(() => {
      const list = screen.getByTestId("task-list");
      expect(within(list).getByText("较早失败任务")).toBeTruthy();
      expect(within(list).queryByText("先开始的运行任务")).toBeNull();
    });
  });

  it("终态任务常驻阶段并支持步骤回放展开", async () => {
    mockTasks = [
      task({
        id: "task-done-steps",
        title: "终态步骤任务",
        state: "succeeded",
        outcome: "success",
        stages: [
          stage("final_stage", "已完成阶段", "succeeded", {
            steps: [
              { timestamp: "2026-09-10T03:00:00Z", operation: "verify_ok" },
            ],
          }),
        ],
      }),
    ];
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    const expandBtn = await screen.findByRole("button", {
      name: /查看详细流程（1 个子节点步骤）/,
    });
    fireEvent.click(expandBtn);

    await waitFor(() => {
      expect(screen.getByText("verify_ok")).toBeTruthy();
    });
  });

  it("泳道徽章正确区分失败/部分成功/等待/完成，且收起已完成保留失败泳道", async () => {
    mockTasks = [
      task({
        id: "task-lane-status",
        title: "多态泳道任务",
        state: "running",
        stages: [
          stage("adapter:codex:sync", "codex 同步", "succeeded"),
          stage("adapter:claude:sync", "claude 同步", "failed"),
          stage("adapter:gemini:sync", "gemini 同步", "partial_success"),
          stage("adapter:qwen:sync", "qwen 同步", "pending"),
        ],
      }),
    ];
    renderModal();

    expect(
      within(screen.getByTestId("task-lane-adapter:codex")).getByText("已完成"),
    ).toBeTruthy();
    expect(
      within(screen.getByTestId("task-lane-adapter:claude")).getByText("失败"),
    ).toBeTruthy();
    expect(
      within(screen.getByTestId("task-lane-adapter:gemini")).getByText(
        "部分成功",
      ),
    ).toBeTruthy();
    expect(
      within(screen.getByTestId("task-lane-adapter:qwen")).getByText("等待"),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "收起已完成" }));

    await waitFor(() => {
      expect(screen.queryByTestId("task-lane-adapter:codex")).toBeNull();
      expect(screen.getByTestId("task-lane-adapter:claude")).toBeTruthy();
      expect(screen.getByTestId("task-lane-adapter:gemini")).toBeTruthy();
      expect(screen.getByTestId("task-lane-adapter:qwen")).toBeTruthy();
    });
  });

  it("点击全局收尾汇合卡可打开检查器查看全局阶段", async () => {
    renderModal();

    fireEvent.click(screen.getByTestId("task-lane-merge"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText("全局收尾")).toBeTruthy();
      expect(within(inspector).getByText("补齐新模型参考价")).toBeTruthy();
    });
  });

  it("无阶段任务有任务级 failures 时仍展示诊断条并可打开异常汇总", async () => {
    mockSelectedTaskId = "task-level-fail";
    mockTasks = [
      task({
        id: "task-level-fail",
        title: "任务级失败",
        state: "failed",
        outcome: "failure",
        stages: [],
        failures: [
          {
            code: "db_locked",
            message: "SQLite 数据库被锁定",
            stage: "task",
            retryable: false,
            timestamp: "2026-09-10T02:00:00Z",
          },
        ],
      }),
    ];
    renderModal();

    expect(screen.getByTestId("task-detail-diagnostics")).toBeTruthy();
    fireEvent.click(screen.getByTestId("task-detail-open-failures"));

    await waitFor(() => {
      const inspector = screen.getByTestId("task-inspector");
      expect(within(inspector).getByText("任务级异常")).toBeTruthy();
      expect(within(inspector).getByText("db_locked")).toBeTruthy();
      expect(within(inspector).getByText("致命异常")).toBeTruthy();
      expect(within(inspector).getByText("SQLite 数据库被锁定")).toBeTruthy();
    });
  });

  it("无任务时顶栏状态摘要仍常驻且展示空态", async () => {
    mockTasks = [];
    renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-status-summary")).toBeTruthy();
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("暂无后台任务")).toBeTruthy();
      expect(
        within(taskList).getByText("当前没有正在执行或保留的任务"),
      ).toBeTruthy();
    });
  });

  it("内层错误边界点击重试不会误调 onClose", async () => {
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => {});
    let shouldThrow = true;
    const throwingTask = task({ id: "boom", state: "running" });
    Object.defineProperty(throwingTask, "title", {
      get() {
        if (shouldThrow) throw new Error("render boom");
        return "已恢复";
      },
    });
    mockTasks = [throwingTask];

    try {
      renderModal();

      await waitFor(() => {
        expect(
          screen.getByRole("heading", { name: "任务中心发生异常" }),
        ).toBeTruthy();
      });

      shouldThrow = false;
      fireEvent.click(screen.getByRole("button", { name: "重试" }));

      await waitFor(() => {
        expect(screen.getByTestId("task-list")).toBeTruthy();
      });
      expect(mockOnClose).not.toHaveBeenCalled();
    } finally {
      consoleError.mockRestore();
    }
  });

  it("搜索无匹配时展示无匹配文案", async () => {
    renderModal();

    fireEvent.change(screen.getByPlaceholderText(/搜索/i), {
      target: { value: "不存在的任务" },
    });

    await waitFor(() => {
      const taskList = screen.getByTestId("task-list");
      expect(within(taskList).getByText("未找到匹配的任务记录")).toBeTruthy();
    });
  });

  it("新文件不使用原生 title 属性", async () => {
    const { container } = renderModal();

    await waitFor(() => {
      expect(screen.getByTestId("task-list")).toBeTruthy();
    });

    const withTitle = container.querySelectorAll("[title]");
    expect(withTitle).toHaveLength(0);
  });
});
