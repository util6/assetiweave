// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider, type Translator } from "../../i18n/I18nProvider";
import { memoryZh } from "../../i18n/resources/zh/memory";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import type {
  MemoryProjectStateView,
  RecentMemoryStateView,
} from "../../types/memory";
import { NotificationBanner } from "../notifications/NotificationBanner";
import { TooltipProvider } from "../ui/tooltip";
import { MemoryRecentWorkspace } from "./MemoryRecentWorkspace";
import { formatShortTime } from "./recent/recentModel";

const mockGetRecentMemorySnapshot = vi.fn();
const mockRefreshMemoryRecentState = vi.fn();
const mockUpdateMemoryNodeStatus = vi.fn();
const mockGetMemoryProjectState = vi.fn();
const mockRebuildMemoryScope = vi.fn();
const mockSubscribeMemoryTasks = vi.fn();

vi.mock("../../services/memory", () => ({
  emptyMemoryScope: () => ({
    app_id: null,
    source_id: null,
    project_path: null,
    session_id: null,
  }),
  getRecentMemorySnapshot: (params?: unknown) =>
    mockGetRecentMemorySnapshot(params),
  refreshMemoryRecentState: (params?: unknown) =>
    mockRefreshMemoryRecentState(params),
  updateMemoryNodeStatus: (params: unknown) =>
    mockUpdateMemoryNodeStatus(params),
  getMemoryProjectState: (slug: string) => mockGetMemoryProjectState(slug),
  rebuildMemoryScope: (scope?: unknown, options?: unknown) =>
    mockRebuildMemoryScope(scope, options),
  subscribeMemoryTasks: (cb: () => void) => mockSubscribeMemoryTasks(cb),
}));

vi.mock("../../app/backgroundTasks/MemoryTaskProvider", () => ({
  useMemoryTasks: () => ({
    task: null,
    tasks: [],
    cancelTask: vi.fn(),
    retryTask: vi.fn(),
    refresh: vi.fn(),
  }),
}));

const t: Translator = (key, vars) => {
  const dict = memoryZh as Record<string, string>;
  let value = dict[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      value = value.split(`{{${k}}}`).join(String(v));
    }
  }
  return value;
};

function makeStateFixture(): RecentMemoryStateView {
  return {
    status: "ready",
    latestAttemptTaskId: null,
    latestAttemptError: null,
    snapshot: {
      snapshotId: "snap-1",
      sequence: 1,
      targetWatermark: "2026-11-13T10:00:00Z",
      windowStart: "2026-11-10T10:00:00Z",
      windowEnd: "2026-11-13T10:00:00Z",
      windowHours: 72,
      publicationKind: "generated",
      reusedFromSnapshotId: null,
      contentGeneratedAt: "2026-11-13T10:00:00Z",
      publishedAt: "2026-11-13T10:00:00Z",
      projects: [
        {
          projectKey: "assetiweave",
          projectTitle: "AssetIWeave",
          projectPath: "/Users/demo/assetiweave",
          summary: "",
          noMaterialChange: false,
          latestActivityAt: "2026-11-13T09:30:00Z",
          sourceSessionCount: 1,
          items: [],
          topics: [
            {
              topicId: "topic-ui",
              topic: "Memory Recent Rewrite",
              updatedAt: "2026-11-13T09:30:00Z",
              nodes: [
                {
                  id: "sess1234#T4",
                  parentId: "sess1234#T1",
                  parentSummary: "Designed topic tree data contract",
                  status: "unexplored",
                  label: "未探索分支",
                  summary: "Add Date Rail timeline switch",
                  recordedAt: "2026-11-13T09:30:00Z",
                  sourceSessionId: "session-uuid-1234",
                  turnIndex: 4,
                  sessionTitle: "Rewrite frontend around .state",
                  sourceAgent: "claude",
                  sessionAvailable: true,
                },
                {
                  id: "sess1234#T2",
                  parentId: null,
                  parentSummary: null,
                  status: "completed",
                  label: "已完成",
                  summary: "Enriched Rust recent_snapshot view",
                  recordedAt: "2026-11-12T15:00:00Z",
                  sourceSessionId: "session-uuid-1234",
                  turnIndex: 2,
                  sessionTitle: "Rewrite frontend around .state",
                  sourceAgent: "claude",
                  sessionAvailable: true,
                },
              ],
            },
          ],
        },
      ],
    },
  };
}

describe("MemoryRecentWorkspace", () => {
  let testQueryClient: QueryClient;

  /** 统一包上独立的 QueryClientProvider、I18nProvider、TooltipProvider 与全局 NotificationBanner。 */
  function render(ui: ReactElement) {
    return rtlRender(
      <QueryClientProvider client={testQueryClient}>
        <I18nProvider i18n={createAppI18nSync("zh")}>
          <TooltipProvider delayDuration={0}>
            {ui}
            <NotificationBanner />
          </TooltipProvider>
        </I18nProvider>
      </QueryClientProvider>,
    );
  }

  afterEach(() => {
    cleanup();
    testQueryClient.clear();
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    vi.unstubAllGlobals();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    testQueryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    testQueryClient.setQueryData(appSettingsKey, {
      config_dir: "/tmp/config",
      config_path: "/tmp/config/settings.json",
      conversation_adapter_dir: "/tmp/adapters",
      settings: {
        ...defaultSettings,
        showStartupNotification: true,
      },
    });
    mockSubscribeMemoryTasks.mockResolvedValue(() => {});
    mockGetRecentMemorySnapshot.mockResolvedValue(makeStateFixture());
    mockRefreshMemoryRecentState.mockResolvedValue(makeStateFixture());
    mockRebuildMemoryScope.mockResolvedValue({
      accepted: true,
      scheduledTaskIds: ["t1"],
      targetWatermark: null,
      reused: false,
    });
    mockUpdateMemoryNodeStatus.mockResolvedValue({
      id: "sess1234#T4",
      parent_id: "sess1234#T1",
      topic_id: "topic-ui",
      summary: "Add Date Rail timeline switch",
      status: "completed",
      source_session_id: "session-uuid-1234",
      turn_index: 4,
      turn_started_at: "2026-11-13T09:30:00Z",
      created_at: "2026-11-13T09:30:00Z",
      updated_at: "2026-11-13T10:00:00Z",
    });
  });

  it("defaults to two-pane project tree view without duplicate focus wall and switches to time view", async () => {
    render(<MemoryRecentWorkspace t={t} />);

    expect(await screen.findByText("项目与主题树")).toBeTruthy();
    expect(screen.queryByTestId("unexplored-focus-panel")).toBeNull();
    expect(screen.queryByTestId("memory-only-last-sync-toggle")).toBeNull();
    expect(screen.getByTestId("recent-topic-tree")).toBeTruthy();
    expect(
      screen.getAllByText("Add Date Rail timeline switch").length,
    ).toBeGreaterThanOrEqual(1);

    fireEvent.click(screen.getByRole("button", { name: /按时间线/ }));

    expect(await screen.findByTestId("memory-date-rail-view")).toBeTruthy();
    expect(screen.getByText("时间线切片")).toBeTruthy();
    expect(screen.queryByTestId("recent-topic-tree")).toBeNull();
  });

  it("updates node status, refreshes snapshot, and allows undo after dismiss", async () => {
    const afterDismiss = makeStateFixture();
    afterDismiss.snapshot!.projects[0].topics![0].nodes[0].status = "completed";
    mockGetRecentMemorySnapshot
      .mockResolvedValueOnce(makeStateFixture())
      .mockResolvedValueOnce(afterDismiss)
      .mockResolvedValueOnce(makeStateFixture());

    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    const dismissButtons = screen.getAllByRole("button", {
      name: "忽略: sess1234#T4",
    });
    fireEvent.click(dismissButtons[0]);

    await waitFor(() => {
      expect(mockUpdateMemoryNodeStatus).toHaveBeenCalledWith({
        nodeId: "sess1234#T4",
        status: "dismissed",
        projectSlug: "assetiweave",
      });
    });

    const workspace = screen.getByTestId("memory-recent-workspace");
    expect(within(workspace).queryByText(/已忽略「/)).toBeNull();
    expect(
      within(workspace).queryByRole("button", { name: "恢复" }),
    ).toBeNull();
    expect(
      workspace.firstElementChild?.querySelectorAll("[data-toolbar-root]"),
    ).toHaveLength(1);
    expect(workspace.firstElementChild?.children).toHaveLength(1);

    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(
      within(notificationRegion).getByText(
        "已忽略「Add Date Rail timeline switch」，仅保留于项目完整历史中。",
      ),
    ).toBeTruthy();

    fireEvent.click(
      within(notificationRegion).getByRole("button", { name: "恢复" }),
    );
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();

    await waitFor(() => {
      expect(mockUpdateMemoryNodeStatus).toHaveBeenLastCalledWith({
        nodeId: "sess1234#T4",
        status: "unexplored",
        projectSlug: "assetiweave",
      });
    });
  });

  it("routes status update, reslice, and generate failures to the global notification banner without inline error banners", async () => {
    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");
    const workspace = screen.getByTestId("memory-recent-workspace");

    mockUpdateMemoryNodeStatus.mockRejectedValueOnce(new Error("status boom"));
    fireEvent.click(
      screen.getByRole("checkbox", { name: "标为已完成: sess1234#T4" }),
    );
    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(
      await within(notificationRegion).findByText("状态更新失败：status boom"),
    ).toBeTruthy();
    expect(within(workspace).queryByRole("alert")).toBeNull();

    mockRefreshMemoryRecentState.mockRejectedValueOnce(
      new Error("reslice boom"),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "按当前时间范围重新切片项目状态",
      }),
    );
    expect(
      await within(notificationRegion).findByText("状态更新失败：reslice boom"),
    ).toBeTruthy();
    expect(within(workspace).queryByRole("alert")).toBeNull();

    mockRebuildMemoryScope.mockRejectedValueOnce(new Error("generate boom"));
    fireEvent.click(screen.getByRole("button", { name: "AI 提炼" }));
    expect(
      await within(notificationRegion).findByText(
        "状态更新失败：generate boom",
      ),
    ).toBeTruthy();
    expect(within(workspace).queryByRole("alert")).toBeNull();
  });

  it("loads full project history on demand and handles reslice & extract actions", async () => {
    const fullProjectState: MemoryProjectStateView = {
      projectKey: "assetiweave",
      projectTitle: "AssetIWeave",
      projectPath: "/Users/demo/assetiweave",
      updatedAt: "2026-11-13T10:00:00Z",
      watermarkCount: 14,
      topics: [
        {
          topicId: "topic-ui",
          topic: "Memory Recent Rewrite",
          updatedAt: "2026-11-13T10:00:00Z",
          nodes: [
            {
              id: "sess1234#T1",
              parentId: null,
              status: "continued",
              label: "延续中",
              summary: "Initial architecture brainstorm",
              recordedAt: "2026-11-10T07:55:00Z",
              sourceSessionId: "session-uuid-1234",
              turnIndex: 1,
              sessionTitle: "Rewrite frontend around .state",
              sourceAgent: "claude",
              sessionAvailable: true,
            },
          ],
        },
      ],
    };
    mockGetMemoryProjectState.mockResolvedValue(fullProjectState);

    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    fireEvent.click(screen.getByRole("button", { name: "查看完整历史树" }));

    await waitFor(() => {
      expect(mockGetMemoryProjectState).toHaveBeenCalledWith("assetiweave");
    });
    expect(
      await screen.findByText("Initial architecture brainstorm"),
    ).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", {
        name: "按当前时间范围重新切片项目状态",
      }),
    );
    await waitFor(() => {
      expect(mockRefreshMemoryRecentState).toHaveBeenCalledWith({
        window: "48h",
        all: false,
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "AI 提炼" }));
    await waitFor(() => {
      expect(mockRebuildMemoryScope).toHaveBeenCalledWith(
        {
          app_id: null,
          source_id: null,
          project_path: null,
          session_id: null,
        },
        { target: "recent", reason: "manual" },
      );
    });
  });

  it("navigates with full sourceSessionId and turn_id when clicking Jump to Turn", async () => {
    const onNavigateSession = vi.fn();
    render(
      <MemoryRecentWorkspace onNavigateSession={onNavigateSession} t={t} />,
    );

    const jumpButtons = await screen.findAllByRole("button", {
      name: "跳回 T4: sess1234#T4",
    });
    fireEvent.click(jumpButtons[0]);

    expect(onNavigateSession).toHaveBeenCalledWith({
      record_kind: "session",
      source_id: null,
      session_id: "session-uuid-1234",
      part_id: null,
      turn_id: null,
      turn_index: 4,
      block_id: null,
    });
  });

  it("filters by search query and resets via clear filters CTA", async () => {
    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    const searchInput = screen.getByPlaceholderText(
      "搜索主题、摘要、会话标题或短 ID...",
    );
    fireEvent.change(searchInput, { target: { value: "non-existent-token" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    expect(await screen.findByText("没有匹配的主题或节点")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "清除筛选" }));

    expect(
      await screen.findByText("Enriched Rust recent_snapshot view"),
    ).toBeTruthy();
  });

  it("renders empty state CTA when no projects exist in selected time range", async () => {
    mockGetRecentMemorySnapshot.mockResolvedValue({
      status: "empty",
      snapshot: null,
      latestAttemptTaskId: null,
      latestAttemptError: null,
    });

    render(<MemoryRecentWorkspace t={t} />);
    expect(await screen.findByText("当前时间段暂无记忆节点")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "立即 AI 提炼记忆" }));
    await waitFor(() => {
      expect(mockRebuildMemoryScope).toHaveBeenCalledWith(
        {
          app_id: null,
          source_id: null,
          project_path: null,
          session_id: null,
        },
        { target: "recent", reason: "manual" },
      );
    });
  });

  it("supports 24h/48h/7d/30d/all presets and custom date range queries", async () => {
    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    expect(screen.queryByTestId("memory-time-range-bar")).toBeNull();
    expect(mockGetRecentMemorySnapshot).toHaveBeenCalledWith({
      window: "48h",
      all: false,
    });

    const toolbar = screen.getByRole("region", { name: "近期记忆工具栏" });
    const trigger = within(toolbar).getByRole("button", {
      name: "选择时间范围",
    });
    expect(trigger.textContent).toContain("48h");

    fireEvent.click(trigger);
    const popover = await screen.findByTestId("memory-time-range-popover");
    fireEvent.click(within(popover).getByRole("button", { name: "7d" }));
    await waitFor(() => {
      expect(mockGetRecentMemorySnapshot).toHaveBeenCalledWith({
        window: "7d",
        all: false,
      });
    });
    expect(screen.queryByTestId("memory-time-range-popover")).toBeNull();
    expect(trigger.textContent).toContain("7d");

    fireEvent.click(trigger);
    const popoverForAll = await screen.findByTestId(
      "memory-time-range-popover",
    );
    fireEvent.click(
      within(popoverForAll).getByRole("button", { name: "全部" }),
    );
    await waitFor(() => {
      expect(mockGetRecentMemorySnapshot).toHaveBeenCalledWith({
        all: true,
      });
    });

    fireEvent.click(trigger);
    const popoverForCustom = await screen.findByTestId(
      "memory-time-range-popover",
    );
    fireEvent.click(
      within(popoverForCustom).getByRole("button", { name: "近7天" }),
    );
    await waitFor(() => {
      expect(mockGetRecentMemorySnapshot).toHaveBeenLastCalledWith(
        expect.objectContaining({
          since: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
          until: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
          all: false,
        }),
      );
    });
    const snapshotCalls = mockGetRecentMemorySnapshot.mock.calls;
    const lastCallArg = snapshotCalls[snapshotCalls.length - 1]?.[0] as {
      since?: string;
      until?: string;
    };
    expect(trigger.textContent).toContain(
      `${lastCallArg.since} ~ ${lastCallArg.until}`,
    );

    fireEvent.click(trigger);
    const popoverForClear = await screen.findByTestId(
      "memory-time-range-popover",
    );
    fireEvent.click(
      within(popoverForClear).getByRole("button", { name: "清空" }),
    );
    expect(screen.queryByTestId("memory-time-range-popover")).toBeNull();
    expect(trigger.textContent).toContain("48h");
    fireEvent.click(
      screen.getByRole("button", {
        name: "按当前时间范围重新切片项目状态",
      }),
    );
    await waitFor(() => {
      expect(mockRefreshMemoryRecentState).toHaveBeenLastCalledWith({
        window: "48h",
        all: false,
      });
    });
  });

  it("toggles binary checkbox between unexplored and completed without window", async () => {
    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    fireEvent.click(
      screen.getByRole("checkbox", { name: "标为已完成: sess1234#T4" }),
    );
    await waitFor(() => {
      expect(mockUpdateMemoryNodeStatus).toHaveBeenCalledWith({
        nodeId: "sess1234#T4",
        status: "completed",
        projectSlug: "assetiweave",
      });
    });

    fireEvent.click(
      screen.getByRole("checkbox", { name: "标为待探索: sess1234#T2" }),
    );
    await waitFor(() => {
      expect(mockUpdateMemoryNodeStatus).toHaveBeenLastCalledWith({
        nodeId: "sess1234#T2",
        status: "unexplored",
        projectSlug: "assetiweave",
      });
    });
  });

  it("highlights lastSync nodes and filters by only-last-sync", async () => {
    const withLastSync = makeStateFixture();
    withLastSync.lastSync = {
      schemaVersion: 1,
      syncedAt: "2026-11-13T10:00:00Z",
      scannedSessions: 2,
      committedCount: 1,
      nodes: [
        {
          projectSlug: "assetiweave",
          topicId: "topic-ui",
          nodeId: "sess1234#T4",
          action: "created",
        },
      ],
    };
    mockGetRecentMemorySnapshot.mockResolvedValue(withLastSync);

    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    expect(screen.queryByTestId("memory-last-sync-bar")).toBeNull();
    const toolbar = screen.getByRole("region", { name: "近期记忆工具栏" });
    const toggleBtn = within(toolbar).getByRole("button", {
      name: "仅看本次新增 (1)",
    });
    expect(toggleBtn.getAttribute("aria-pressed")).toBe("false");

    fireEvent.pointerEnter(toggleBtn);
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toContain("本次同步新增/更新 1 个节点");
    const expectedTime = formatShortTime("2026-11-13T10:00:00Z");
    expect(tooltip.textContent).toContain(`上次同步：${expectedTime}`);

    expect(screen.getAllByTestId("last-sync-badge").length).toBeGreaterThan(0);
    expect(screen.getByText("Enriched Rust recent_snapshot view")).toBeTruthy();

    fireEvent.click(toggleBtn);
    expect(toggleBtn.getAttribute("aria-pressed")).toBe("true");
    expect(screen.queryByText("Enriched Rust recent_snapshot view")).toBeNull();
    expect(screen.getByText("Add Date Rail timeline switch")).toBeTruthy();

    fireEvent.click(toggleBtn);
    expect(toggleBtn.getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByText("Enriched Rust recent_snapshot view")).toBeTruthy();
  });

  it("reuses the cached snapshot on remount without a skeleton or a second request", async () => {
    const view = render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");
    expect(mockGetRecentMemorySnapshot).toHaveBeenCalledTimes(1);

    view.unmount();

    render(<MemoryRecentWorkspace t={t} />);
    expect(await screen.findByTestId("recent-topic-tree")).toBeTruthy();
    // 切走再切回：命中缓存，不闪骨架屏也不再请求一次快照。
    expect(screen.queryByRole("status")).toBeNull();
    expect(mockGetRecentMemorySnapshot).toHaveBeenCalledTimes(1);
  });

  it("restores the view, filters and expanded history after remount", async () => {
    const fullProjectState: MemoryProjectStateView = {
      projectKey: "assetiweave",
      projectTitle: "AssetIWeave",
      projectPath: "/Users/demo/assetiweave",
      updatedAt: "2026-11-13T10:00:00Z",
      watermarkCount: 14,
      topics: [
        {
          topicId: "topic-ui",
          topic: "Memory Recent Rewrite",
          updatedAt: "2026-11-13T10:00:00Z",
          nodes: [
            {
              id: "sess1234#T1",
              parentId: null,
              status: "continued",
              label: "延续中",
              summary: "Initial architecture brainstorm",
              recordedAt: "2026-11-10T07:55:00Z",
              sourceSessionId: "session-uuid-1234",
              turnIndex: 1,
              sessionTitle: "Rewrite frontend around .state",
              sourceAgent: "claude",
              sessionAvailable: true,
            },
          ],
        },
      ],
    };
    mockGetMemoryProjectState.mockResolvedValue(fullProjectState);

    const view = render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    const trigger = screen.getByRole("button", { name: "选择时间范围" });
    fireEvent.click(trigger);
    const popover = await screen.findByTestId("memory-time-range-popover");
    fireEvent.click(within(popover).getByRole("button", { name: "7d" }));
    await waitFor(() => {
      expect(mockGetRecentMemorySnapshot).toHaveBeenLastCalledWith({
        window: "7d",
        all: false,
      });
    });
    fireEvent.click(screen.getByRole("button", { name: "查看完整历史树" }));
    await screen.findByText("Initial architecture brainstorm");
    expect(mockGetMemoryProjectState).toHaveBeenCalledTimes(1);

    view.unmount();

    // 重新挂载后，时间范围、展开态与全量历史全部来自保活状态 + 查询缓存。
    render(<MemoryRecentWorkspace t={t} />);
    expect(
      await screen.findByText("Initial architecture brainstorm"),
    ).toBeTruthy();
    expect(mockGetMemoryProjectState).toHaveBeenCalledTimes(1);
    expect(mockGetRecentMemorySnapshot).toHaveBeenLastCalledWith({
      window: "7d",
      all: false,
    });
  });

  it("supports kind filtering, deep field search, topic description, and copy resume prompt", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });

    const fixture = makeStateFixture();
    const topic = fixture.snapshot!.projects[0].topics![0];
    topic.description = "围绕断点恢复改造 Memory 卡片体验";
    topic.nodes = [
      {
        ...topic.nodes[0],
        kind: "task",
        context: "先修好了 IPC camelCase 包装。",
        todo: {
          whyPending: "waiting-kind-filter-token",
          nextStep: "run-vitest-next-step",
          verdict: "unverified",
        },
      },
      {
        ...topic.nodes[1],
        kind: "decision",
        detail: "decision-detail-token",
        statusReason: "已确认完成",
      },
      {
        id: "sess1234#T5",
        parentId: null,
        status: "unexplored",
        label: "Legacy node",
        summary: "Legacy node without kind field",
        recordedAt: "2026-11-11T10:00:00Z",
        sourceSessionId: "session-uuid-1234",
        turnIndex: 5,
        sessionTitle: "Legacy session",
        sourceAgent: "claude",
        sessionAvailable: true,
      },
    ];
    mockGetRecentMemorySnapshot.mockResolvedValue(fixture);

    render(<MemoryRecentWorkspace t={t} />);
    await screen.findByTestId("recent-topic-tree");

    expect(
      screen.getByText("围绕断点恢复改造 Memory 卡片体验"),
    ).toBeTruthy();
    expect(screen.getByText("Legacy node without kind field")).toBeTruthy();

    // Filter by kind = task -> hides decision and legacy node
    const toolbar = screen.getByRole("region", { name: "近期记忆工具栏" });
    const kindTrigger = within(toolbar).getByRole("button", {
      name: "按类型筛选",
    });
    fireEvent.pointerDown(kindTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.click(await screen.findByRole("menuitem", { name: "任务" }));

    await waitFor(() => {
      expect(screen.queryByText("Legacy node without kind field")).toBeNull();
      expect(screen.queryByText("Enriched Rust recent_snapshot view")).toBeNull();
    });
    expect(screen.getByText("Add Date Rail timeline switch")).toBeTruthy();

    // Copy resume prompt from workspace card -> writes clipboard + shows toast
    fireEvent.click(screen.getByTestId("copy-resume-prompt-btn"));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledTimes(1);
    });
    expect(writeText.mock.calls[0]?.[0] as string).toContain(
      "run-vitest-next-step",
    );
    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(
      within(notificationRegion).getByText(
        "已复制接续 Prompt，可直接粘贴到新会话。",
      ),
    ).toBeTruthy();

    // Search hits todo.whyPending while kind filter is active
    const searchInput = screen.getByPlaceholderText(
      "搜索主题、摘要、会话标题或短 ID...",
    );
    fireEvent.change(searchInput, {
      target: { value: "waiting-kind-filter-token" },
    });
    fireEvent.keyDown(searchInput, { key: "Enter" });
    expect(
      await screen.findByText("Add Date Rail timeline switch"),
    ).toBeTruthy();

    // Search miss -> clear filters resets kindFilter too
    fireEvent.change(searchInput, { target: { value: "no-match-anywhere" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });
    expect(await screen.findByText("没有匹配的主题或节点")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "清除筛选" }));

    expect(
      await screen.findByText("Legacy node without kind field"),
    ).toBeTruthy();
    expect(
      screen.getByText("Enriched Rust recent_snapshot view"),
    ).toBeTruthy();

    // Search hits completed node detail
    fireEvent.change(searchInput, {
      target: { value: "decision-detail-token" },
    });
    fireEvent.keyDown(searchInput, { key: "Enter" });
    expect(
      await screen.findByText("Enriched Rust recent_snapshot view"),
    ).toBeTruthy();
    expect(screen.queryByText("Legacy node without kind field")).toBeNull();
  });
});
