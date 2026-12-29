// @vitest-environment jsdom

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { TaskCenterModal } from "./TaskCenterModal";
import type { TaskView } from "../../types/taskCenter";
import type {
  AgentSessionGetResult,
  AgentSessionRef,
  AgentSessionView,
} from "../../types/agentSession";

const mockCancelTask = vi.hoisted(() => vi.fn());
const mockRetryTask = vi.hoisted(() => vi.fn());
const mockClearTerminal = vi.hoisted(() => vi.fn());
const mockSetSelectedTaskId = vi.hoisted(() => vi.fn());
const mockGetAgentSession = vi.hoisted(() => vi.fn());
const mockSubscribeAgentSessionUpdated = vi.hoisted(() =>
  vi.fn().mockResolvedValue(() => {}),
);

let mockTasks: TaskView[] = [];
let mockSelectedTaskId: string | null = null;
let mockActiveCount = 0;
let mockFailureCount = 0;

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
    activeCount: mockActiveCount,
    failureCount: mockFailureCount,
  }),
}));

vi.mock("../../services/agentSessionService", () => ({
  getAgentSession: (params: unknown) => mockGetAgentSession(params),
  subscribeAgentSessionUpdated: (ref: unknown, cb: unknown) =>
    mockSubscribeAgentSessionUpdated(ref, cb),
}));

describe("TaskCenterModal - Agent Session Observer (T09)", () => {
  const sampleSessionRef: AgentSessionRef = {
    schemaVersion: 1,
    value: "agent-session://session-1/memory-job-1/turn-1",
  };

  const sampleSessionView: AgentSessionView = {
    schemaVersion: 1,
    sessionRef: sampleSessionRef,
    executionId: "exec-1",
    purpose: "session_memory",
    mode: "observer",
    agent: {
      id: "agent-memory-1",
      displayName: "Memory Extraction Agent",
      model: "gpt-4o",
      protocol: "acp",
    },
    context: {
      memoryScope: "session",
      memoryJobId: "mem-job-1",
      taskId: "task-mem-1",
    },
    state: "active",
    capabilities: {
      read: true,
      send: false,
      stop: false,
      retry: false,
      queue: false,
      interrupt: false,
      attach: false,
      mention: false,
      slashCommand: false,
    },
    revision: 2,
    eventCount: 3,
    items: [
      {
        identity: {
          session_id: "s-1",
          turn_id: "t-1",
          item_id: "item-req-1",
          member_id: "m-1",
          execution_id: "exec-1",
        },
        kind: "user_message",
        sequence: 1,
        delivery: "live",
        state: "completed",
        text: "请提取本次会话的长期记忆要点",
        status: null,
        code: null,
      },
      {
        identity: {
          session_id: "s-1",
          turn_id: "t-1",
          item_id: "item-text-1",
          member_id: "m-1",
          execution_id: "exec-1",
        },
        kind: "assistant_text",
        sequence: 2,
        delivery: "live",
        state: "completed",
        text: "正在分析对话关键决策和技术选型...",
        status: null,
        code: null,
      },
    ],
    retention: {
      maxItems: 50,
      maxEvents: 200,
      maxBytes: 1048576,
      truncated: false,
      evictedItemCount: 0,
      rejectedEventCount: 0,
    },
    updatedAt: "2026-09-10T15:00:00Z",
  };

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
    mockGetAgentSession.mockReset();
    mockSubscribeAgentSessionUpdated.mockClear();

    mockSelectedTaskId = "task-mem-1";
    mockActiveCount = 1;
    mockFailureCount = 0;
    mockTasks = [
      {
        id: "task-mem-1",
        kind: "Memory",
        title: "Session 记忆提取",
        state: "running",
        startedAt: "2026-09-10T14:59:00Z",
        updatedAt: "2026-09-10T15:00:00Z",
        stages: [
          {
            id: "stage-extract",
            name: "增量消息归纳",
            status: "succeeded",
            metrics: [],
            failures: [],
          },
          {
            id: "stage-agent",
            name: "Agent 执行与反思",
            status: "running",
            metrics: [],
            failures: [],
            agentSessionRef: sampleSessionRef,
          },
        ],
        metrics: [],
        failures: [],
        capabilities: {
          cancellable: true,
          retryable: false,
          clearable: false,
        },
        revision: 1,
        agentSessionRef: sampleSessionRef,
      },
    ];
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("renders '查看执行现场' button on stages having agentSessionRef", () => {
    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    // 单分支任务退化为紧凑行；打开检查器后按阶段渲染「查看执行现场」
    fireEvent.click(screen.getByTestId("task-lane-compact"));

    // Stage 1 has no agentSessionRef
    expect(
      screen.queryByTestId("task-stage-view-session-stage-extract"),
    ).toBeNull();

    // Stage 2 has agentSessionRef
    const btn = screen.getByTestId("task-stage-view-session-stage-agent");
    expect(btn).toBeTruthy();
    expect(btn.textContent).toContain("查看执行现场");
  });

  it("navigates to observer view on click, fetches session and renders read-only workspace", async () => {
    mockGetAgentSession.mockResolvedValueOnce(sampleSessionView);

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    const btn = screen.getByTestId("task-stage-view-session-stage-agent");
    fireEvent.click(btn);

    // Observer container should be rendered
    expect(screen.getByTestId("task-agent-session-observer")).toBeTruthy();
    expect(screen.getByText("只读观察模式")).toBeTruthy();

    // Session service should have been called
    await waitFor(() => {
      expect(mockGetAgentSession).toHaveBeenCalledWith({
        sessionRef: sampleSessionRef,
      });
    });

    // Content should be rendered in AgentSessionWorkspace
    await waitFor(() => {
      expect(screen.getByText("Memory Extraction Agent")).toBeTruthy();
      expect(screen.getByText("请提取本次会话的长期记忆要点")).toBeTruthy();
      expect(
        screen.getByText("正在分析对话关键决策和技术选型..."),
      ).toBeTruthy();
    });

    // 无「返回任务」按钮；由详情区「拓扑 | 现场」视图切换切回
    expect(screen.queryByTestId("task-observer-back-btn")).toBeNull();
    fireEvent.click(screen.getByTestId("task-view-topology"));

    await waitFor(() => {
      expect(screen.queryByTestId("task-agent-session-observer")).toBeNull();
    });
    // 切回拓扑后检查器仍保持打开（视图切换不复位检查器状态）
    expect(
      screen.getByTestId("task-stage-view-session-stage-agent"),
    ).toBeTruthy();
  });

  it("gracefully shows unavailable empty state when session is expired or not found", async () => {
    const unavailableResult: AgentSessionGetResult = {
      schemaVersion: 1,
      sessionRef: sampleSessionRef,
      state: "unavailable",
      reason: "notFoundOrExpired",
    };
    mockGetAgentSession.mockResolvedValueOnce(unavailableResult);

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    const btn = screen.getByTestId("task-stage-view-session-stage-agent");
    fireEvent.click(btn);

    await waitFor(() => {
      expect(
        screen.getByTestId("task-agent-observer-unavailable"),
      ).toBeTruthy();
      expect(screen.getByText(/该阶段执行现场已过期/)).toBeTruthy();
    });
  });

  it("handles project and recall memory task observer navigation", async () => {
    const projectSessionRef: AgentSessionRef = {
      schemaVersion: 1,
      value: "agent-session://project-memory/proj-job-1",
    };
    const projectSessionView: AgentSessionView = {
      ...sampleSessionView,
      sessionRef: projectSessionRef,
      context: {
        memoryScope: "project",
        memoryJobId: "proj-job-1",
        taskId: "task-project-1",
      },
      agent: {
        id: "builtin:assistant",
        displayName: "Project Memory Agent",
        model: "gpt-4o",
        protocol: "builtin",
      },
      items: [
        {
          identity: {
            session_id: "s-proj",
            turn_id: "t-proj",
            item_id: "item-proj-1",
            member_id: "project_memory",
            execution_id: "project-memory-job:proj-job-1",
          },
          kind: "assistant_text",
          sequence: 1,
          delivery: "live",
          state: "completed",
          text: "正在提取项目架构决策与模块边界...",
          status: null,
          code: null,
        },
      ],
    };

    mockTasks = [
      {
        id: "task-project-1",
        kind: "ProjectMemory",
        title: "Project 记忆沉淀",
        state: "running",
        startedAt: "2026-09-10T14:59:00Z",
        updatedAt: "2026-09-10T15:00:00Z",
        stages: [
          {
            id: "agent_execution",
            name: "执行 Project Memory Agent",
            status: "running",
            metrics: [],
            failures: [],
            agentSessionRef: projectSessionRef,
          },
        ],
        metrics: [],
        failures: [],
        capabilities: {
          cancellable: true,
          retryable: false,
          clearable: false,
        },
        revision: 1,
        agentSessionRef: projectSessionRef,
      },
    ];
    mockSelectedTaskId = "task-project-1";
    mockGetAgentSession.mockResolvedValueOnce(projectSessionView);

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    const btn = screen.getByTestId("task-stage-view-session-agent_execution");
    fireEvent.click(btn);

    await waitFor(() => {
      expect(screen.getByText("Project Memory Agent")).toBeTruthy();
      expect(
        screen.getByText("正在提取项目架构决策与模块边界..."),
      ).toBeTruthy();
    });
  });

  it("renders custom reason text when session unavailable has another reason", async () => {
    const customUnavailableResult: AgentSessionGetResult = {
      schemaVersion: 1,
      sessionRef: sampleSessionRef,
      state: "unavailable",
      reason: "租户隔离校验失败：无权查看其他租户执行现场",
    };
    mockGetAgentSession.mockResolvedValueOnce(customUnavailableResult);

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    const btn = screen.getByTestId("task-stage-view-session-stage-agent");
    fireEvent.click(btn);

    await waitFor(() => {
      expect(
        screen.getByTestId("task-agent-observer-unavailable"),
      ).toBeTruthy();
      expect(
        screen.getByText("租户隔离校验失败：无权查看其他租户执行现场"),
      ).toBeTruthy();
    });
  });

  it("stops polling after session reaches terminal state", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const terminalView: AgentSessionView = {
      ...sampleSessionView,
      state: "terminal",
    };
    mockGetAgentSession.mockResolvedValue(terminalView);

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-lane-compact"));
    fireEvent.click(screen.getByTestId("task-stage-view-session-stage-agent"));

    await waitFor(() => {
      expect(mockGetAgentSession).toHaveBeenCalledTimes(1);
    });

    await vi.advanceTimersByTimeAsync(5000);
    expect(mockGetAgentSession).toHaveBeenCalledTimes(1);
  });

  it("supports switching between multiple sessions via picker chips", async () => {
    const secondRef: AgentSessionRef = {
      schemaVersion: 1,
      value: "agent-session://session-2/memory-job-2/turn-1",
    };
    const secondView: AgentSessionView = {
      ...sampleSessionView,
      sessionRef: secondRef,
      agent: {
        ...sampleSessionView.agent,
        displayName: "Second Session Agent",
      },
      items: [],
    };
    mockTasks = [
      {
        ...mockTasks[0],
        stages: [
          {
            id: "stage-1",
            name: "阶段 1",
            status: "running",
            metrics: [],
            failures: [],
            agentSessionRef: sampleSessionRef,
          },
          {
            id: "stage-2",
            name: "阶段 2",
            status: "running",
            metrics: [],
            failures: [],
            agentSessionRef: secondRef,
          },
        ],
      },
    ];
    mockGetAgentSession.mockImplementation(
      ({ sessionRef }: { sessionRef: AgentSessionRef }) =>
        Promise.resolve(
          sessionRef.value === secondRef.value ? secondView : sampleSessionView,
        ),
    );

    render(
      <I18nProvider>
        <TaskCenterModal onClose={vi.fn()} open={true} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByTestId("task-view-scene"));

    await waitFor(() => {
      expect(screen.getByTestId("task-scene-session-picker")).toBeTruthy();
      expect(screen.getByText("Memory Extraction Agent")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("task-scene-session-1"));

    await waitFor(() => {
      expect(mockGetAgentSession).toHaveBeenCalledWith({
        sessionRef: secondRef,
      });
      expect(screen.getByText("Second Session Agent")).toBeTruthy();
    });
  });
});
