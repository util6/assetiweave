// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  configure,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import { MemoryPage } from "../../pages/memory/MemoryPage";
import { useMemoryUiStore } from "../../store/ui/memoryUiStore";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import type {
  MemoryProjectStateView,
  MemoryRecallSession,
  MemoryRecallTurn,
  RecentMemoryStateView,
  RecentTreeNodeView,
} from "../../types/memory";
import {
  readScrollCoverage,
  sampleScrollCoverage,
} from "../common/rendering/__fixtures__/scrollCoverage";
import { TooltipProvider } from "../ui/tooltip";

configure({ asyncUtilTimeout: 10_000 });

const VIEWPORT_HEIGHT = 560;
const VIEWPORT_WIDTH = 960;

const mockGetRecentMemorySnapshot = vi.fn();
const mockRefreshMemoryRecentState = vi.fn();
const mockUpdateMemoryNodeStatus = vi.fn();
const mockGetMemoryProjectState = vi.fn();
const mockRebuildMemoryScope = vi.fn();
const mockSubscribeMemoryTasks = vi.fn();
const mockCreateMemoryRecallSession = vi.fn();
const mockGetMemoryRecallSession = vi.fn();
const mockSearchMemoryRecall = vi.fn();
const mockSendMemoryRecallTurn = vi.fn();
const mockCancelMemoryRecallTurn = vi.fn();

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
  createMemoryRecallSession: (scope?: unknown) =>
    mockCreateMemoryRecallSession(scope),
  getMemoryRecallSession: (id: string) => mockGetMemoryRecallSession(id),
  searchMemoryRecall: (params: unknown) => mockSearchMemoryRecall(params),
  sendMemoryRecallTurn: (id: string, query: string) =>
    mockSendMemoryRecallTurn(id, query),
  cancelMemoryRecallTurn: (turnId: string) =>
    mockCancelMemoryRecallTurn(turnId),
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

function makeNodes(
  prefix: string,
  count: number,
  day: number,
): RecentTreeNodeView[] {
  return Array.from({ length: count }, (_, idx) => {
    const seq = idx + 1;
    const hour = String(seq % 24).padStart(2, "0");
    return {
      id: `${prefix}#T${seq}`,
      parentId: idx > 0 ? `${prefix}#T${seq - 1}` : null,
      parentSummary: null,
      status: seq % 3 === 0 ? "completed" : "unexplored",
      label: seq % 3 === 0 ? "已完成" : "未探索分支",
      summary: `${prefix} Node ${String(seq).padStart(3, "0")}`,
      recordedAt: `2026-11-${String(day).padStart(2, "0")}T${hour}:00:00Z`,
      sourceSessionId: `session-${prefix}-${seq}`,
      turnIndex: seq,
      sessionTitle: `${prefix} Session ${seq}`,
      sourceAgent: "codex",
      sessionAvailable: true,
    };
  });
}

function makeLargeStateFixture(): RecentMemoryStateView {
  return {
    status: "ready",
    latestAttemptTaskId: null,
    latestAttemptError: null,
    snapshot: {
      snapshotId: "snap-large",
      sequence: 1,
      targetWatermark: "2026-11-15T10:00:00Z",
      windowStart: "2026-11-12T10:00:00Z",
      windowEnd: "2026-11-15T10:00:00Z",
      windowHours: 72,
      publicationKind: "generated",
      reusedFromSnapshotId: null,
      contentGeneratedAt: "2026-11-15T10:00:00Z",
      publishedAt: "2026-11-15T10:00:00Z",
      projects: [
        {
          projectKey: "alpha",
          projectTitle: "Project Alpha",
          projectPath: "/repo/alpha",
          summary: "",
          noMaterialChange: false,
          latestActivityAt: "2026-11-15T09:00:00Z",
          sourceSessionCount: 8,
          items: [],
          topics: [
            {
              topicId: "topic-a1",
              topic: "Alpha Topic One",
              updatedAt: "2026-11-15T09:00:00Z",
              nodes: makeNodes("alpha-a1", 40, 15),
            },
            {
              topicId: "topic-a2",
              topic: "Alpha Topic Two",
              updatedAt: "2026-11-14T09:00:00Z",
              nodes: makeNodes("alpha-a2", 40, 14),
            },
          ],
        },
        {
          projectKey: "beta",
          projectTitle: "Project Beta",
          projectPath: "/repo/beta",
          summary: "",
          noMaterialChange: false,
          latestActivityAt: "2026-11-13T09:00:00Z",
          sourceSessionCount: 6,
          items: [],
          topics: [
            {
              topicId: "topic-b1",
              topic: "Beta Topic One",
              updatedAt: "2026-11-13T09:00:00Z",
              nodes: makeNodes("beta-b1", 40, 13),
            },
            {
              topicId: "topic-b2",
              topic: "Beta Topic Two",
              updatedAt: "2026-11-12T09:00:00Z",
              nodes: makeNodes("beta-b2", 40, 12),
            },
          ],
        },
      ],
    },
  };
}

function makeFullProjectStateFixture(): MemoryProjectStateView {
  return {
    projectKey: "alpha",
    projectTitle: "Project Alpha",
    projectPath: "/repo/alpha",
    updatedAt: "2026-11-15T10:00:00Z",
    watermarkCount: 18,
    topics: [
      {
        topicId: "topic-a1",
        topic: "Alpha Topic One",
        updatedAt: "2026-11-15T09:00:00Z",
        nodes: makeNodes("alpha-a1", 40, 15),
      },
      {
        topicId: "topic-a2",
        topic: "Alpha Topic Two",
        updatedAt: "2026-11-14T09:00:00Z",
        nodes: makeNodes("alpha-a2", 40, 14),
      },
      {
        topicId: "topic-a-archive",
        topic: "Alpha Archived History",
        updatedAt: "2026-10-05T09:00:00Z",
        nodes: makeNodes("alpha-hist", 60, 5),
      },
    ],
  };
}

function makeRecallSessionFixture(turnCount: number): MemoryRecallSession {
  const turns: MemoryRecallTurn[] = Array.from(
    { length: turnCount },
    (_, index) => ({
      id: `recall-turn-${index + 1}`,
      sessionId: "recall-session-1",
      sequence: index,
      conversationSessionId: "conv-session-1",
      conversationTurnId: `conv-turn-${index + 1}`,
      status: "completed",
      userText: `Recall question ${index + 1}`,
      structuredOutput: {
        answer: `Recall answer ${index + 1}`,
        sessionReferences: [],
        contentReferences: [],
        followUpSuggestions: [],
      },
      lastError: null,
      createdAt: "2026-11-15T10:00:00Z",
      updatedAt: "2026-11-15T10:01:00Z",
    }),
  );
  return {
    id: "recall-session-1",
    status: "active",
    scope: {
      app_id: null,
      source_id: null,
      project_path: null,
      session_id: null,
    },
    executionContextKey: "default",
    agentId: "codex",
    model: null,
    turnCount,
    activeTurnId: null,
    lastError: null,
    createdAt: "2026-11-15T10:00:00Z",
    updatedAt: "2026-11-15T10:01:00Z",
    turns,
  };
}

function rect(top: number, height: number): DOMRect {
  return {
    bottom: top + height,
    height,
    left: 0,
    right: VIEWPORT_WIDTH,
    top,
    width: VIEWPORT_WIDTH,
    x: 0,
    y: top,
    toJSON: () => ({}),
  } as DOMRect;
}

function estimateMountedVirtualItemHeight(key: string): number {
  if (key.startsWith("project:")) return 68;
  if (key.startsWith("project-banner:")) return 48;
  if (key.startsWith("topic:")) return 44;
  if (key.startsWith("date:")) return 44;
  if (key.startsWith("date-project:")) return 34;
  if (key.startsWith("node:") || key.startsWith("date-node:")) {
    return key.endsWith("#T1") ? 138 : 168;
  }
  return 180;
}

function stubVirtualLayout(options?: { clampScrollTop?: boolean }) {
  const scrollOffsets = new WeakMap<HTMLElement, number>();

  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return this.hasAttribute("data-render-safe-scroll-surface")
        ? VIEWPORT_HEIGHT
        : 0;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => VIEWPORT_WIDTH,
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get(this: HTMLElement) {
      if (this.hasAttribute("data-render-safe-scroll-surface")) {
        return VIEWPORT_HEIGHT;
      }
      const key = this.dataset.virtualItemKey;
      return key ? estimateMountedVirtualItemHeight(key) : 120;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "scrollHeight", {
    configurable: true,
    get(this: HTMLElement) {
      if (!this.hasAttribute("data-render-safe-scroll-surface")) {
        return this.clientHeight;
      }
      const collection = this.querySelector<HTMLElement>(
        "[data-virtualized-collection]",
      );
      if (collection) {
        const inlineHeight = Number.parseFloat(collection.style.height || "0");
        if (inlineHeight > 0) {
          return Math.max(this.clientHeight, inlineHeight);
        }
        return Math.max(this.clientHeight, collection.children.length * 180);
      }
      return Math.max(this.clientHeight, 960);
    },
  });

  if (options?.clampScrollTop) {
    Object.defineProperty(HTMLElement.prototype, "scrollTop", {
      configurable: true,
      get(this: HTMLElement) {
        return scrollOffsets.get(this) ?? 0;
      },
      set(this: HTMLElement, next: number) {
        if (!this.hasAttribute("data-render-safe-scroll-surface")) {
          scrollOffsets.set(this, next);
          return;
        }
        const maxTop = Math.max(0, this.scrollHeight - this.clientHeight);
        const clamped = Math.max(0, Math.min(next, maxTop));
        scrollOffsets.set(this, clamped);
      },
    });
  }

  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function getRect(this: HTMLElement) {
      if (this.hasAttribute("data-render-safe-scroll-surface")) {
        return rect(0, VIEWPORT_HEIGHT);
      }
      if (this.hasAttribute("data-virtualized-collection")) {
        const inlineHeight = Number.parseFloat(this.style.height || "0");
        const fallbackHeight = this.children.length * 180;
        return rect(0, inlineHeight > 0 ? inlineHeight : fallbackHeight);
      }
      if (this.dataset.virtualItemKey) {
        const surface = this.closest<HTMLElement>(
          "[data-render-safe-scroll-surface]",
        );
        const height = estimateMountedVirtualItemHeight(
          this.dataset.virtualItemKey,
        );
        const match = /translateY\(([-\d.]+)px\)/.exec(
          this.style.transform || "",
        );
        const start = match
          ? Number.parseFloat(match[1] ?? "0")
          : Number.parseInt(this.dataset.index ?? "0", 10) * (height + 12);
        return rect(start - (surface?.scrollTop ?? 0), height);
      }
      return rect(0, 0);
    },
  );

  vi.stubGlobal(
    "ResizeObserver",
    class ResizeObserverMock {
      private cb: ResizeObserverCallback;
      private active = true;
      constructor(cb: ResizeObserverCallback) {
        this.cb = cb;
      }
      observe(target: Element) {
        if (!target.hasAttribute("data-render-safe-scroll-surface")) return;
        const element = target as HTMLElement;
        queueMicrotask(() => {
          if (!this.active) return;
          this.cb(
            [
              {
                target,
                borderBoxSize: [
                  {
                    blockSize: element.clientHeight,
                    inlineSize: element.clientWidth,
                  },
                ],
                contentBoxSize: [
                  {
                    blockSize: element.clientHeight,
                    inlineSize: element.clientWidth,
                  },
                ],
                contentRect: {
                  width: element.clientWidth,
                  height: element.clientHeight,
                  top: 0,
                  left: 0,
                  right: element.clientWidth,
                  bottom: element.clientHeight,
                  x: 0,
                  y: 0,
                  toJSON: () => ({}),
                },
              } as unknown as ResizeObserverEntry,
            ],
            this as unknown as ResizeObserver,
          );
        });
      }
      unobserve() {}
      disconnect() {
        this.active = false;
      }
    },
  );
}

function renderWithProviders(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    queryClient,
    ...rtlRender(
      <QueryClientProvider client={queryClient}>
        <I18nProvider i18n={createAppI18nSync("zh")}>
          <TooltipProvider delayDuration={0}>{ui}</TooltipProvider>
        </I18nProvider>
      </QueryClientProvider>,
    ),
  };
}

describe("MemoryPage & MemoryRecent/Recall 虚拟渲染与页头协同", () => {
  const originalScrollTopDescriptor = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    "scrollTop",
  );

  afterEach(() => {
    cleanup();
    if (originalScrollTopDescriptor) {
      Object.defineProperty(
        HTMLElement.prototype,
        "scrollTop",
        originalScrollTopDescriptor,
      );
    }
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    resetWorkspaceUiStores();
    mockGetRecentMemorySnapshot.mockResolvedValue(makeLargeStateFixture());
    mockRefreshMemoryRecentState.mockResolvedValue(makeLargeStateFixture());
    mockUpdateMemoryNodeStatus.mockResolvedValue({
      snapshotId: "snap-large",
      nodeId: "alpha-a1#T1",
      status: "completed",
      label: "已完成",
    });
    mockGetMemoryProjectState.mockResolvedValue(makeFullProjectStateFixture());
    mockSubscribeMemoryTasks.mockResolvedValue(() => {});
    mockCreateMemoryRecallSession.mockResolvedValue(
      makeRecallSessionFixture(0),
    );
    mockGetMemoryRecallSession.mockResolvedValue(null);
    stubVirtualLayout();
  });

  it(
    "在完整 MemoryPage 壳层下通过 160+ 节点跨度采样覆盖、主题折叠、全量历史展开与日期轴虚拟化",
    { timeout: 30_000 },
    async () => {
      const onNavigate = vi.fn();
      const { container } = renderWithProviders(
        <MemoryPage activeSubNavId="recent" onNavigate={onNavigate} />,
      );

      await waitFor(() => {
        expect(
          container.querySelector('[data-node-id="alpha-a1#T1"]'),
        ).toBeTruthy();
      });

      // 外层由 WorkspacePageShell 提供 .app-bounded-route，且工具栏投射进 [data-workspace-toolbar]
      expect(container.querySelector(".app-bounded-route")).toBeTruthy();
      const toolbarHost = container.querySelector("[data-workspace-toolbar]");
      expect(toolbarHost).toBeTruthy();
      expect(
        within(toolbarHost as HTMLElement).getByRole("button", {
          name: "按时间线",
        }),
      ).toBeTruthy();

      const primary = container.querySelector<HTMLElement>(
        '[data-scroll-role="primary"]',
      );
      expect(primary).toBeInstanceOf(HTMLElement);
      if (!primary) return;

      const mountedNodesInitial =
        container.querySelectorAll("[data-node-id]").length;
      expect(mountedNodesInitial).toBeGreaterThan(0);
      expect(mountedNodesInitial).toBeLessThan(45);

      // 多跨度跳转采样（16 组跳变比例 × 3 帧 = 48 次采样），确保视口无白屏断层
      const samples = await act(async () => sampleScrollCoverage(primary));
      expect(samples).toHaveLength(48);
      for (const sample of samples) {
        expect(sample.viewportValid, `ratio ${sample.ratio}`).toBe(true);
        expect(sample.coverage, `ratio ${sample.ratio}`).toBeGreaterThanOrEqual(
          0.999,
        );
      }

      // 折叠主题并在深滚往返后保持折叠状态不丢失
      const toggleTopicBtn = await within(primary).findByRole("button", {
        name: /Alpha Topic One/,
      });
      fireEvent.click(toggleTopicBtn);
      await waitFor(() => {
        expect(
          container.querySelector('[data-node-id="alpha-a1#T1"]'),
        ).toBeNull();
      });
      expect(useMemoryUiStore.getState().collapsedTopicKeys).toContain(
        "alpha::topic-a1",
      );

      act(() => {
        primary.scrollTop = 3200;
        fireEvent.scroll(primary, { target: { scrollTop: 3200 } });
      });
      act(() => {
        primary.scrollTop = 0;
        fireEvent.scroll(primary, { target: { scrollTop: 0 } });
      });
      const expandTopicBtn = await within(primary).findByRole("button", {
        name: /Alpha Topic One/,
      });
      expect(
        container.querySelector('[data-node-id="alpha-a1#T1"]'),
      ).toBeNull();

      // 重新展开主题并触发项目全量历史加载（getMemoryProjectState 追加 60 条历史节点）
      fireEvent.click(expandTopicBtn);
      await waitFor(() => {
        expect(
          container.querySelector('[data-node-id="alpha-a1#T1"]'),
        ).toBeTruthy();
      });

      const localSidebar = container.querySelector<HTMLElement>(
        '[data-scroll-role="local"]',
      );
      expect(localSidebar).toBeTruthy();
      const showHistoryButtons = within(localSidebar!).getAllByRole("button", {
        name: "查看完整历史树",
      });
      fireEvent.click(showHistoryButtons[0]!);
      await waitFor(() => {
        expect(mockGetMemoryProjectState).toHaveBeenCalledWith("alpha");
      });
      await waitFor(() => {
        expect(
          primary.querySelector('[data-virtual-item-key="project-banner:alpha"]'),
        ).toBeTruthy();
        const mountedAfterHistory =
          container.querySelectorAll("[data-node-id]").length;
        expect(mountedAfterHistory).toBeGreaterThan(0);
        expect(mountedAfterHistory).toBeLessThan(45);
      });

      // 切换到按时间线视图，验证日期轴流同样保持虚拟窗口与视口覆盖
      fireEvent.click(screen.getByRole("button", { name: "按时间线" }));
      expect(await screen.findByTestId("memory-date-rail-view")).toBeTruthy();
      await waitFor(() => {
        const mountedDateNodes =
          container.querySelectorAll("[data-node-id]").length;
        expect(mountedDateNodes).toBeGreaterThan(0);
        expect(mountedDateNodes).toBeLessThan(45);
      });
      expect(readScrollCoverage(primary).coverage).toBeGreaterThanOrEqual(
        0.999,
      );
    },
  );

  it("在深滚收起页头后点击左侧索引树切换项目，主滚动区重置到顶部并自动展开页头", async () => {
    const { container } = renderWithProviders(
      <MemoryPage activeSubNavId="recent" />,
    );

    await waitFor(() => {
      expect(
        container.querySelector('[data-node-id="alpha-a1#T1"]'),
      ).toBeTruthy();
    });

    const header = container.querySelector<HTMLElement>("[data-collapsed]");
    const primary = container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    const localSidebar = container.querySelector<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    expect(header).toBeTruthy();
    expect(primary).toBeTruthy();
    expect(localSidebar).toBeTruthy();
    if (!header || !primary || !localSidebar) return;

    act(() => {
      primary.scrollTop = 1200;
      fireEvent.scroll(primary, { target: { scrollTop: 1200 } });
    });
    expect(header.getAttribute("data-collapsed")).toBe("true");

    // 点击左栏 Project Beta，右侧主阅读流必须回到顶部并同步展开页头
    const betaSidebarBtn = within(localSidebar).getByRole("button", {
      name: /Project Beta/,
    });
    fireEvent.click(betaSidebarBtn);

    await waitFor(() => {
      expect(primary.scrollTop).toBe(0);
      expect(useMemoryUiStore.getState().recentScrollTop).toBe(0);
      expect(header.getAttribute("data-collapsed")).toBe("false");
    });
  });

  it("在首帧虚拟高度为 0px 会钳制 scrollTop 的真实环境下，仍能可靠恢复 recentScrollTop 并同步折叠页头", async () => {
    stubVirtualLayout({ clampScrollTop: true });
    useMemoryUiStore.getState().setRecentScrollTop(900);

    const { container } = renderWithProviders(
      <MemoryPage activeSubNavId="recent" />,
    );

    await waitFor(() => {
      expect(
        container.querySelector('[data-node-id="alpha-a1#T1"]'),
      ).toBeTruthy();
    });

    const header = container.querySelector<HTMLElement>("[data-collapsed]");
    const primary = container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(header).toBeTruthy();
    expect(primary).toBeTruthy();
    if (!header || !primary) return;

    await waitFor(() => {
      expect(primary.scrollTop).toBe(900);
      expect(header.getAttribute("data-collapsed")).toBe("true");
    });
  });

  it(
    "MemoryRecallWorkspace 兼顾短会话网格间距、长会话虚拟化与子视图切换页头自愈",
    { timeout: 20_000 },
    async () => {
      // 1. 短会话（5 轮 < 12）：保持非虚拟化 grid gap-3 间距
      mockCreateMemoryRecallSession.mockResolvedValueOnce(
        makeRecallSessionFixture(5),
      );
      const { container, unmount } = renderWithProviders(
        <MemoryPage activeSubNavId="recall" />,
      );

      await screen.findByText("Recall question 1");
      const shortCollection = container.querySelector<HTMLElement>(
        "[data-virtualized-collection]",
      );
      expect(shortCollection?.className).toContain("grid");
      expect(shortCollection?.className).toContain("gap-3");
      unmount();

      // 2. 长会话（25 轮 >= 12）：启用主滚动面虚拟化且左栏保持 local 滚动隔离
      resetWorkspaceUiStores();
      mockCreateMemoryRecallSession.mockResolvedValueOnce(
        makeRecallSessionFixture(25),
      );
      const longRender = renderWithProviders(
        <MemoryPage activeSubNavId="recall" />,
      );

      await screen.findByText("Recall question 1");
      const recallPrimary = longRender.container.querySelector<HTMLElement>(
        '[data-scroll-role="primary"]',
      );
      const recallLocal = longRender.container.querySelector<HTMLElement>(
        '[data-scroll-role="local"]',
      );
      expect(recallPrimary).toBeTruthy();
      expect(recallLocal).toBeTruthy();
      if (!recallPrimary) return;

      const mountedTurnItems = recallPrimary.querySelectorAll(
        "[data-virtual-item-key]",
      ).length;
      expect(mountedTurnItems).toBeGreaterThan(0);
      expect(mountedTurnItems).toBeLessThan(20);
      expect(readScrollCoverage(recallPrimary).coverage).toBeGreaterThanOrEqual(
        0.999,
      );
      longRender.unmount();

      // 3. 从已折叠页头的 recent 切换到加载态 recall 时，主滚动面卸载自动自愈展开页头
      resetWorkspaceUiStores();
      let resolveRecall!: (value: MemoryRecallSession) => void;
      mockCreateMemoryRecallSession.mockImplementationOnce(
        () =>
          new Promise<MemoryRecallSession>((resolve) => {
            resolveRecall = resolve;
          }),
      );

      const switchQueryClient = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      });
      const switchI18n = createAppI18nSync("zh");
      const renderSwitchTree = (subNavId: "recent" | "recall") => (
        <QueryClientProvider client={switchQueryClient}>
          <I18nProvider i18n={switchI18n}>
            <TooltipProvider delayDuration={0}>
              <MemoryPage activeSubNavId={subNavId} />
            </TooltipProvider>
          </I18nProvider>
        </QueryClientProvider>
      );

      const switchRender = rtlRender(renderSwitchTree("recent"));

      await waitFor(() => {
        expect(
          switchRender.container.querySelector('[data-node-id="alpha-a1#T1"]'),
        ).toBeTruthy();
      });
      const recentPrimary = switchRender.container.querySelector<HTMLElement>(
        '[data-scroll-role="primary"]',
      );
      const shellHeader =
        switchRender.container.querySelector<HTMLElement>("[data-collapsed]");
      expect(recentPrimary).toBeTruthy();
      expect(shellHeader).toBeTruthy();
      if (!recentPrimary || !shellHeader) return;

      act(() => {
        recentPrimary.scrollTop = 900;
        fireEvent.scroll(recentPrimary, { target: { scrollTop: 900 } });
      });
      expect(shellHeader.getAttribute("data-collapsed")).toBe("true");

      switchRender.rerender(renderSwitchTree("recall"));

      // recall 处于创建会话加载态，主滚动面卸载，页头必须自愈展开
      await waitFor(() => {
        expect(shellHeader.getAttribute("data-collapsed")).toBe("false");
      });

      await act(async () => {
        resolveRecall(makeRecallSessionFixture(0));
      });
      switchRender.unmount();
    },
  );
});
