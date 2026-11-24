// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryTaskProvider } from "../../app/backgroundTasks/MemoryTaskProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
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
  getMemoryRecallSession: vi.fn(async () => null),
  searchMemoryRecall: vi.fn(async () => null),
  sendMemoryRecallTurn: vi.fn(),
  cancelMemoryRecallTurn: vi.fn(),
}));

function renderMemoryPage(
  activeSubNavId: string,
  onNavigate?: (target: unknown) => void,
) {
  return render(
    <I18nProvider i18n={createAppI18nSync("zh")}>
      <MemoryTaskProvider>
        <MemoryPage activeSubNavId={activeSubNavId} onNavigate={onNavigate} />
      </MemoryTaskProvider>
    </I18nProvider>,
  );
}

describe("MemoryPage", () => {
  afterEach(() => {
    cleanup();
  });

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("only renders the Recent workspace for the default entry point", async () => {
    renderMemoryPage("recent");
    expect(await screen.findByText("当前窗口暂无近期记忆")).toBeTruthy();
    expect(screen.getAllByText("72h").length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText("今日 / 继续工作")).toBeNull();
    expect(screen.queryByText("自动 Dream")).toBeNull();
  });

  it("renders Recall in its own dedicated view", async () => {
    renderMemoryPage("recall");
    expect(
      await screen.findByRole("heading", { name: "深度回忆" }),
    ).toBeTruthy();
    expect(screen.queryByText("当前窗口暂无近期记忆")).toBeNull();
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

    expect(
      (await screen.findAllByText("48h")).length,
    ).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("跳回 T21")).toBeTruthy();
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
      question_id: null,
      part_id: null,
      turn_id: "18",
      block_id: "18",
    });

    fireEvent.click(
      screen.getByRole("button", { name: "筛选仅待探索分支（当前 1 条）" }),
    );
    expect(screen.getByText("Unexplored branch summary")).toBeTruthy();
    expect(screen.queryByText("Completed node summary")).toBeNull();
  });
});
