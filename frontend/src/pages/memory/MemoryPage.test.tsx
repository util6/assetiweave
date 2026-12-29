// @vitest-environment jsdom
import {
  cleanup,
  render as rtlRender,
  screen,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryTaskProvider } from "../../app/backgroundTasks/MemoryTaskProvider";
import { TooltipProvider } from "../../components/ui/tooltip";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { MemoryPage } from "./MemoryPage";

vi.mock("../../services/memory", () => ({
  emptyMemoryScope: () => ({
    app_id: null,
    source_id: null,
    project_path: null,
    session_id: null,
  }),
  getRecentMemorySnapshot: vi.fn(async () => ({
    status: "empty",
    snapshot: null,
    latestAttemptTaskId: null,
    latestAttemptError: null,
  })),
  refreshMemoryRecentState: vi.fn(async () => ({
    status: "empty",
    snapshot: null,
    latestAttemptTaskId: null,
    latestAttemptError: null,
  })),
  updateMemoryNodeStatus: vi.fn(),
  getMemoryProjectState: vi.fn(async () => null),
  rebuildMemoryScope: vi.fn(async () => ({
    accepted: true,
    scheduledTaskIds: [],
    targetWatermark: null,
    reused: false,
  })),
  listMemoryPublicTasks: vi.fn(async () => []),
  getMemoryPublicTask: vi.fn(async () => null),
  cancelMemoryPublicTask: vi.fn(),
  retryMemoryPublicTask: vi.fn(),
  subscribeMemoryTasks: vi.fn(async () => () => {}),
  createMemoryRecallSession: vi.fn(async () => ({
    id: "recall-1",
    status: "active",
    scope: {
      app_id: null,
      source_id: null,
      project_path: null,
      session_id: null,
    },
    executionContextKey: "ctx-1",
    agentId: "claude",
    model: null,
    turnCount: 0,
    activeTurnId: null,
    lastError: null,
    createdAt: "2026-11-13T00:00:00Z",
    updatedAt: "2026-11-13T00:00:00Z",
    turns: [],
  })),
  getMemoryRecallSession: vi.fn(async (sessionId: string) => ({
    id: sessionId,
    status: "active",
    scope: {
      app_id: null,
      source_id: null,
      project_path: null,
      session_id: null,
    },
    executionContextKey: "ctx-1",
    agentId: "claude",
    model: null,
    turnCount: 0,
    activeTurnId: null,
    lastError: null,
    createdAt: "2026-11-13T00:00:00Z",
    updatedAt: "2026-11-13T00:00:00Z",
    turns: [],
  })),
  searchMemoryRecall: vi.fn(async () => null),
  sendMemoryRecallTurn: vi.fn(),
  cancelMemoryRecallTurn: vi.fn(),
}));

function renderMemoryPage(
  activeSubNavId: string,
  onNavigate?: (target: unknown) => void,
) {
  return renderWithClient(
    <MemoryPage activeSubNavId={activeSubNavId} onNavigate={onNavigate} />,
  );
}

let testQueryClient: QueryClient;

function renderWithClient(ui: ReactElement) {
  return rtlRender(
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <TooltipProvider delayDuration={0}>
          <MemoryTaskProvider>{ui}</MemoryTaskProvider>
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

describe("MemoryPage", () => {
  afterEach(() => {
    cleanup();
    testQueryClient.clear();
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
    resetWorkspaceUiStores();
    testQueryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
  });

  it("only renders the Recent workspace for the default entry point", async () => {
    renderMemoryPage("recent");
    expect(await screen.findByText("当前时间段暂无记忆节点")).toBeTruthy();
    expect(screen.getAllByText("48h").length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText("今日 / 继续工作")).toBeNull();
    expect(screen.queryByText("自动 Dream")).toBeNull();
  });

  it("renders Recall in its own dedicated view", async () => {
    renderMemoryPage("recall");
    expect(
      await screen.findByRole("heading", { name: "深度回忆" }),
    ).toBeTruthy();
    expect(screen.queryByText("当前时间段暂无记忆节点")).toBeNull();
  });

  it("interpolates window hours, parent context, turn jump, and filters via unexplored metric chip", async () => {
    const memorySvc = await import("../../services/memory");
    vi.mocked(memorySvc.getRecentMemorySnapshot).mockResolvedValueOnce({
      status: "ready",
      latestAttemptTaskId: null,
      latestAttemptError: null,
      snapshot: {
        snapshotId: "snap-1",
        sequence: 1,
        targetWatermark: "2026-11-19T15:57:00Z",
        windowStart: "2026-11-17T15:57:00Z",
        windowEnd: "2026-11-19T15:57:00Z",
        windowHours: 48,
        publicationKind: "generated",
        reusedFromSnapshotId: null,
        contentGeneratedAt: "2026-11-19T15:57:00Z",
        publishedAt: "2026-11-19T15:57:00Z",
        projects: [
          {
            projectKey: "assetiweave",
            projectTitle: "AssetIWeave",
            projectPath: "/Users/demo/assetiweave",
            summary: "",
            noMaterialChange: false,
            latestActivityAt: "2026-11-19T15:57:00Z",
            sourceSessionCount: 1,
            items: [],
            topics: [
              {
                topicId: "topic-1",
                topic: "Memory Rewrite",
                updatedAt: "2026-11-19T15:57:00Z",
                nodes: [
                  {
                    id: "578cd34e#T21",
                    parentId: "578cd34e#T18",
                    parentSummary: "Initial screening summary",
                    status: "unexplored",
                    label: "待探索",
                    summary: "Unexplored branch summary",
                    recordedAt: "2026-11-19T15:57:00Z",
                    sourceSessionId:
                      "conversation-session-578cd34e000011112222333344445555666677778888999900001111",
                    turnIndex: 21,
                    sessionTitle: "Audit Session",
                    sourceAgent: "antigravity",
                    sessionAvailable: true,
                  },
                  {
                    id: "578cd34e#T18",
                    parentId: null,
                    parentSummary: null,
                    status: "completed",
                    label: "已完成",
                    summary: "Completed node summary",
                    recordedAt: "2026-11-19T14:00:00Z",
                    sourceSessionId:
                      "conversation-session-578cd34e000011112222333344445555666677778888999900001111",
                    turnIndex: 18,
                    sessionTitle: "Audit Session",
                    sourceAgent: "antigravity",
                    sessionAvailable: true,
                  },
                ],
              },
            ],
          },
        ],
      },
    });

    const onNavigate = vi.fn();
    const { fireEvent } = await import("@testing-library/react");
    renderMemoryPage("recent", onNavigate);

    expect(await screen.findByText("跳回 T21")).toBeTruthy();
    expect(screen.getAllByText("48h").length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText("578cd34e").length).toBeGreaterThanOrEqual(2);
    const parentJumpBtn = screen.getByRole("button", {
      name: "跳回父会话 578cd34e · T18",
    });
    expect(parentJumpBtn.textContent).toBe("T18");
    expect(screen.getByText("Initial screening summary")).toBeTruthy();
    expect(screen.getByText("Completed node summary")).toBeTruthy();

    fireEvent.click(parentJumpBtn);
    expect(onNavigate).toHaveBeenCalledWith({
      record_kind: "session",
      source_id: null,
      session_id:
        "conversation-session-578cd34e000011112222333344445555666677778888999900001111",
      part_id: null,
      turn_id: null,
      turn_index: 18,
      block_id: null,
    });

    fireEvent.click(
      screen.getByRole("button", { name: "筛选仅待探索分支（当前 1 条）" }),
    );
    expect(screen.getByText("Unexplored branch summary")).toBeTruthy();
    expect(screen.queryByText("Completed node summary")).toBeNull();
  });

  it("enforces strict three-segment layout with a single toolbar and zero banners even when lastSync has new nodes", async () => {
    const memorySvc = await import("../../services/memory");
    vi.mocked(memorySvc.getRecentMemorySnapshot).mockResolvedValueOnce({
      status: "ready",
      latestAttemptTaskId: null,
      latestAttemptError: null,
      lastSync: {
        schemaVersion: 1,
        syncedAt: "2026-11-19T15:57:00Z",
        scannedSessions: 2,
        committedCount: 1,
        nodes: [
          {
            projectSlug: "assetiweave",
            topicId: "topic-1",
            nodeId: "578cd34e#T21",
            action: "created",
          },
        ],
      },
      snapshot: {
        snapshotId: "snap-three-seg",
        sequence: 1,
        targetWatermark: "2026-11-19T15:57:00Z",
        windowStart: "2026-11-17T15:57:00Z",
        windowEnd: "2026-11-19T15:57:00Z",
        windowHours: 48,
        publicationKind: "generated",
        reusedFromSnapshotId: null,
        contentGeneratedAt: "2026-11-19T15:57:00Z",
        publishedAt: "2026-11-19T15:57:00Z",
        projects: [
          {
            projectKey: "assetiweave",
            projectTitle: "AssetIWeave",
            projectPath: "/Users/demo/assetiweave",
            summary: "",
            noMaterialChange: false,
            latestActivityAt: "2026-11-19T15:57:00Z",
            sourceSessionCount: 1,
            items: [],
            topics: [
              {
                topicId: "topic-1",
                topic: "Memory Rewrite",
                updatedAt: "2026-11-19T15:57:00Z",
                nodes: [
                  {
                    id: "578cd34e#T21",
                    parentId: null,
                    parentSummary: null,
                    status: "unexplored",
                    label: "待探索",
                    summary: "Single toolbar invariant check",
                    recordedAt: "2026-11-19T15:57:00Z",
                    sourceSessionId: "session-1",
                    turnIndex: 21,
                    sessionTitle: "Audit Session",
                    sourceAgent: "claude",
                    sessionAvailable: true,
                  },
                ],
              },
            ],
          },
        ],
      },
    });

    const { container } = renderMemoryPage("recent");
    expect(
      await screen.findByText("Single toolbar invariant check"),
    ).toBeTruthy();

    const shell = container.querySelector(".app-bounded-route");
    expect(shell).toBeTruthy();
    expect(shell?.children).toHaveLength(3);

    const headerWrapper = shell?.children[0] as HTMLElement;
    const toolbarHost = shell?.children[1] as HTMLElement;
    const contentWrapper = shell?.children[2] as HTMLElement;

    expect(headerWrapper.hasAttribute("data-collapsed")).toBe(true);
    expect(toolbarHost.hasAttribute("data-workspace-toolbar")).toBe(true);
    expect(contentWrapper.getAttribute("data-testid")).toBe(
      "memory-recent-workspace",
    );

    expect(toolbarHost.querySelectorAll("[data-toolbar-root]")).toHaveLength(1);
    expect(toolbarHost.firstElementChild?.children).toHaveLength(1);
    expect(
      within(toolbarHost).getByRole("button", { name: "选择时间范围" }),
    ).toBeTruthy();
    expect(
      within(toolbarHost).getByRole("button", { name: "仅看本次新增 (1)" }),
    ).toBeTruthy();

    expect(screen.queryByTestId("memory-last-sync-bar")).toBeNull();
    expect(screen.queryByTestId("memory-time-range-bar")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
