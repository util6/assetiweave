// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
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
    status: "ready",
    latestAttemptTaskId: null,
    latestAttemptError: null,
    snapshot: {
      snapshotId: "snap-scroll",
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
                  id: "578cd34e#T18",
                  parentId: null,
                  parentSummary: null,
                  status: "completed",
                  label: "已完成",
                  summary: "Completed node summary",
                  recordedAt: "2026-11-19T15:57:00Z",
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
    scope: {
      app_id: null,
      source_id: null,
      project_path: null,
      session_id: null,
    },
    projectPath: "",
    agentId: "codex",
    model: null,
    activeTurnId: null,
    turnCount: 0,
    turns: [],
  })),
  getMemoryRecallSession: vi.fn(async () => null),
  searchMemoryRecall: vi.fn(async () => null),
  sendMemoryRecallTurn: vi.fn(),
  cancelMemoryRecallTurn: vi.fn(),
}));

function renderMemoryPage() {
  return render(
    <I18nProvider i18n={createAppI18nSync("zh")}>
      <MemoryTaskProvider>
        <MemoryPage activeSubNavId="recent" />
      </MemoryTaskProvider>
    </I18nProvider>,
  );
}

describe("MemoryPage 页头滚动捕获", () => {
  afterEach(() => {
    cleanup();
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
  });

  it("只由主滚动面板驱动页头，次级面板滚动不影响 data-collapsed", async () => {
    const { container } = renderMemoryPage();

    expect(await screen.findByText("Completed node summary")).toBeTruthy();

    const header = container.querySelector("[data-collapsed]");
    const primary = container.querySelector('[data-scroll-role="primary"]');
    const secondary = container.querySelector('[data-scroll-role="local"]');

    expect(header).toBeTruthy();
    expect(primary).toBeInstanceOf(HTMLElement);
    // 左栏侧边栏使用 RenderSafeScrollSurface 默认的 scrollRole="local"。
    expect(secondary).toBeInstanceOf(HTMLElement);
    if (!header || !primary || !secondary) return;

    expect(secondary.contains(primary)).toBe(false);
    expect(header.getAttribute("data-collapsed")).toBe("false");

    secondary.scrollTop = 400;
    fireEvent.scroll(secondary);
    expect(header.getAttribute("data-collapsed")).toBe("false");

    primary.scrollTop = 400;
    fireEvent.scroll(primary);
    expect(header.getAttribute("data-collapsed")).toBe("true");

    secondary.scrollTop = 0;
    fireEvent.scroll(secondary);
    expect(header.getAttribute("data-collapsed")).toBe("true");

    primary.scrollTop = 0;
    fireEvent.scroll(primary);
    expect(header.getAttribute("data-collapsed")).toBe("false");
  });

  it("切换回溯视图后仍由右侧主滚动区驱动页头，左侧会话列表保持局部滚动隔离", async () => {
    const { container } = render(
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <MemoryTaskProvider>
          <MemoryPage activeSubNavId="recall" />
        </MemoryTaskProvider>
      </I18nProvider>,
    );

    const primary = await waitFor(() => {
      const element = container.querySelector('[data-scroll-role="primary"]');
      expect(element).toBeInstanceOf(HTMLElement);
      return element as HTMLElement;
    });
    const local = container.querySelector('[data-scroll-role="local"]');
    const header = container.querySelector("[data-collapsed]");

    expect(local).toBeInstanceOf(HTMLElement);
    expect(header).toBeInstanceOf(HTMLElement);
    if (!local || !header) return;

    expect(local.contains(primary)).toBe(false);
    expect(header.getAttribute("data-collapsed")).toBe("false");

    local.scrollTop = 320;
    fireEvent.scroll(local);
    expect(header.getAttribute("data-collapsed")).toBe("false");

    primary.scrollTop = 320;
    fireEvent.scroll(primary);
    expect(header.getAttribute("data-collapsed")).toBe("true");

    primary.scrollTop = 0;
    fireEvent.scroll(primary);
    expect(header.getAttribute("data-collapsed")).toBe("false");
  });
});
