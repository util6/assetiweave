// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../../i18n/I18nProvider";
import { memoryZh } from "../../../i18n/resources/zh/memory";
import { useNotificationStore } from "../../../store/notifications/notificationStore";
import type {
  CapabilityRunDetail,
  CapabilityRunRecord,
} from "../../../types/orchestration";
import { TooltipProvider } from "../../ui/tooltip";
import { MemoryRunsDrawer } from "./MemoryRunsDrawer";

const mockListRuns = vi.fn();
const mockGetRun = vi.fn();
const mockCancelRun = vi.fn();
const mockRetryRun = vi.fn();
const mockRetrySession = vi.fn();

vi.mock("../../../services/orchestration", () => ({
  listOrchestrationRuns: (params?: unknown) => mockListRuns(params),
  getOrchestrationRun: (runId: string) => mockGetRun(runId),
  cancelOrchestrationRun: (runId: string) => mockCancelRun(runId),
}));

vi.mock("../../../services/memory", () => ({
  retryFailedMemoryCognitionRun: (runId: string) => mockRetryRun(runId),
  retryMemoryCognitionSession: (sessionId: string) =>
    mockRetrySession(sessionId),
}));

const t: Translator = (key, vars) => {
  let value = (memoryZh as Record<string, string>)[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      value = value.split(`{{${k}}}`).join(String(v));
    }
  }
  return value;
};

const failedRun: CapabilityRunRecord = {
  id: "run-failed-1",
  capabilityId: "memory.cognition",
  status: "failed",
  triggerKind: "manual",
  providerInstanceId: "codex-main",
  modelId: "gpt-5",
  summaryJson: {
    batchesPlanned: 2,
    batchesSucceeded: 1,
    batchesFailed: 1,
    commitsApplied: 3,
    channelsUsed: ["controlled_acp_sandbox"],
    presync: {
      status: "partial",
      warning: "codex adapter timed out",
    },
  },
  createdAt: "2026-12-29T10:00:00Z",
  updatedAt: "2026-12-29T10:01:00Z",
  finishedAt: "2026-12-29T10:01:00Z",
};

const activeRun: CapabilityRunRecord = {
  ...failedRun,
  id: "run-active-2",
  status: "running",
  summaryJson: {
    batchesPlanned: 1,
    commitsApplied: 0,
  },
};

const failedRunDetail: CapabilityRunDetail = {
  run: failedRun,
  tasks: [
    {
      id: "task-1",
      runId: failedRun.id,
      taskKey: "assetiweave#1",
      ordinal: 1,
      status: "succeeded",
      payloadJson: { projectSlug: "assetiweave" },
      cursorJson: {
        actualChannel: "in_process_proxy_fallback",
        channelFallbackReason: "acp binary missing",
        stepsTaken: 4,
        commitsApplied: 3,
        skippedSessions: [
          {
            sessionId: "sess-skip-1",
            shortId: "skip0001",
            title: "Quick greeting check",
            reason: "pure chitchat with no engineering change",
          },
        ],
      },
      createdAt: "2026-12-29T10:00:01Z",
      updatedAt: "2026-12-29T10:00:30Z",
    },
    {
      id: "task-2",
      runId: failedRun.id,
      taskKey: "other-app#1",
      ordinal: 2,
      status: "failed",
      payloadJson: { projectSlug: "other-app" },
      cursorJson: null,
      errorCode: "timeout",
      errorMessage: "provider request timed out",
      createdAt: "2026-12-29T10:00:31Z",
      updatedAt: "2026-12-29T10:01:00Z",
    },
  ],
  attempts: [
    {
      id: "att-1",
      runId: failedRun.id,
      taskId: "task-1",
      attemptNo: 1,
      providerInstanceId: "codex-main",
      modelId: "gpt-5-codex",
      repairCount: 0,
      elapsedMs: 1200,
      usageJson: { inputTokens: 800, outputTokens: 200 },
      createdAt: "2026-12-29T10:00:10Z",
    },
    {
      id: "att-2",
      runId: failedRun.id,
      taskId: "task-2",
      attemptNo: 1,
      providerInstanceId: "codex-main",
      modelId: "gpt-5-codex",
      repairCount: 0,
      elapsedMs: 800,
      usageJson: { totalTokens: 500 },
      createdAt: "2026-12-29T10:00:40Z",
    },
  ],
  gates: [],
};

function renderDrawer(
  onRetryStarted = vi.fn(),
  extraProps?: {
    activeMemoryTask?: import("../../../types/memory").MemoryTaskView | null;
    onCancelActiveTask?: () => Promise<void> | void;
  },
) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider delayDuration={0}>
        <MemoryRunsDrawer
          activeMemoryTask={extraProps?.activeMemoryTask}
          onCancelActiveTask={extraProps?.onCancelActiveTask}
          onClose={vi.fn()}
          onRetryStarted={onRetryStarted}
          t={t}
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

describe("MemoryRunsDrawer", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useNotificationStore.getState().clear();
    mockListRuns.mockResolvedValue([failedRun, activeRun]);
    mockGetRun.mockImplementation(async (runId: string) =>
      runId === failedRun.id
        ? failedRunDetail
        : { run: activeRun, tasks: [], attempts: [], gates: [] },
    );
    mockRetryRun.mockResolvedValue({
      accepted: true,
      scheduledTaskIds: ["retry-task-1"],
      targetWatermark: null,
      reused: false,
    });
    mockRetrySession.mockResolvedValue({
      accepted: true,
      scheduledTaskIds: ["rescue-task-1"],
      targetWatermark: null,
      reused: false,
    });
    mockCancelRun.mockResolvedValue({ ...activeRun, status: "cancelled" });
  });

  afterEach(() => {
    cleanup();
    useNotificationStore.getState().clear();
  });

  it("renders model, channels, fallback reason, presync warning, totals, retry failed batches, and skipped session rescue", async () => {
    const onRetryStarted = vi.fn();
    renderDrawer(onRetryStarted);

    expect(await screen.findByText("gpt-5-codex")).toBeTruthy();
    expect(screen.getByText(/受控 ACP（Channel A）/)).toBeTruthy();
    expect(screen.getByText(/进程内代理（Channel B）/)).toBeTruthy();
    expect(screen.getByText(/acp binary missing/)).toBeTruthy();
    expect(screen.getByText(/codex adapter timed out/)).toBeTruthy();
    expect(screen.getByText("2.0s")).toBeTruthy();
    expect(screen.getByText("1500")).toBeTruthy();
    expect(screen.getByText(/provider request timed out/)).toBeTruthy();
    expect(screen.getByText("Quick greeting check")).toBeTruthy();

    fireEvent.click(screen.getByTestId("retry-failed-run-btn"));
    await waitFor(() => {
      expect(mockRetryRun).toHaveBeenCalledWith("run-failed-1");
    });

    fireEvent.click(screen.getByTestId("rescue-skipped-session-btn"));
    await waitFor(() => {
      expect(mockRetrySession).toHaveBeenCalledWith("sess-skip-1");
    });

    expect(onRetryStarted).toHaveBeenCalledTimes(2);
    // Silent background submission: no success toast banners on retry/rescue.
    expect(
      useNotificationStore
        .getState()
        .notifications.filter((n) => n.tone === "success"),
    ).toHaveLength(0);
  });

  it("allows cancelling an active run and invokes active task cancellation when present", async () => {
    const onCancelActiveTask = vi.fn().mockResolvedValue(undefined);
    renderDrawer(vi.fn(), {
      activeMemoryTask: {
        id: "task-live-1",
        status: "running",
        kind: "memory",
        progress: null,
        started_at: "2026-12-29T10:00:00Z",
        finished_at: null,
        result: null,
        error: null,
        detail: {},
      },
      onCancelActiveTask,
    });
    await screen.findByText("gpt-5-codex");

    fireEvent.click(screen.getByRole("button", { name: /运行中/ }));
    const cancelBtn = await screen.findByRole("button", {
      name: "取消本次运行",
    });
    fireEvent.click(cancelBtn);

    await waitFor(() => {
      expect(onCancelActiveTask).toHaveBeenCalledTimes(1);
      expect(mockCancelRun).toHaveBeenCalledWith("run-active-2");
    });
  });

  it("renders error state when loading runs or run detail fails", async () => {
    mockListRuns.mockRejectedValueOnce({
      code: "INTERNAL",
      message: "runs query exploded",
    });
    renderDrawer();
    expect(await screen.findByText(/runs query exploded/)).toBeTruthy();

    cleanup();
    mockListRuns.mockResolvedValueOnce([failedRun]);
    mockGetRun.mockRejectedValueOnce({
      code: "INTERNAL",
      message: "detail query exploded",
    });
    renderDrawer();
    expect(await screen.findByText(/detail query exploded/)).toBeTruthy();
  });
});
