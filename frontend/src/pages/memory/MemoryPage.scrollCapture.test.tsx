// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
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
  createMemoryRecallSession: vi.fn(),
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
    const primary = container.querySelector(
      '[data-collapsible-scroll="primary"]',
    );
    const secondary = Array.from(
      container.querySelectorAll(".overflow-y-auto"),
    ).find((element) => !element.hasAttribute("data-collapsible-scroll"));

    expect(header).toBeTruthy();
    expect(primary).toBeInstanceOf(HTMLElement);
    // 第一个未打标记的溢出容器即左栏侧边栏，用来代表所有次级滚动面板。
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
});
