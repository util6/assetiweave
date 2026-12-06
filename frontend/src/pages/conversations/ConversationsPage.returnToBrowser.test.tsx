/* @vitest-environment jsdom */
import type {
  ConversationSessionDetail,
  ConversationTurnDetail,
} from "../../types";

import {
  act,
  cleanup,
  configure,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { I18nProvider } from "../../i18n/I18nProvider";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type {
  ConversationAdapter,
  ConversationSessionListItem,
} from "../../types";
import { ConversationsPage } from "./ConversationsPage";

const getConversationSessionMock = vi.hoisted(() => vi.fn());
const getWebRecordSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const listWebRecordSessionsMock = vi.hoisted(() => vi.fn());

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({ startSync: vi.fn(), taskFor: () => null }),
}));

vi.mock("../../app/backgroundTasks/SearchIndexProvider", () => ({
  useSearchIndex: () => ({
    rebuild: vi.fn(),
    refresh: vi.fn(),
    status: { health: "ready" },
    task: null,
  }),
}));

vi.mock("../../store/settings/useAppSettings", async () => {
  const actual = await vi.importActual<
    typeof import("../../store/settings/useAppSettings")
  >("../../store/settings/useAppSettings");
  return {
    ...actual,
    useAppSettings: () => ({
      resetSettings: vi.fn(),
      retrySave: vi.fn(),
      setColumnLayout: vi.fn(),
      setColumnLayoutAsync: vi.fn().mockResolvedValue(undefined),
      settings: defaultSettings,
      settingsError: null,
      settingsLoaded: true,
      storageInfo: {},
      updateSetting: vi.fn(),
    }),
  };
});

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    getConversationSession: getConversationSessionMock,
    getWebRecordSession: getWebRecordSessionMock,
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
    listWebRecordSessions: listWebRecordSessionsMock,
  };
});

const now = "2026-11-09T00:00:00Z";
const SESSION_COUNT = 12;

// 整页 + 虚拟化 + 渲染调度器在并行跑多个测试文件时可能超出默认 1s。
configure({ asyncUtilTimeout: 5_000 });
const PARENT_SESSION_ID = "alpha-session-1";
const CHILD_SESSION_ID = "child-session-1";

function createMockLocalStorage(): Storage {
  const store = new Map<string, string>();
  return {
    get length() {
      return store.size;
    },
    clear() {
      store.clear();
    },
    getItem(key) {
      return store.get(key) ?? null;
    },
    key(index) {
      return Array.from(store.keys())[index] ?? null;
    },
    removeItem(key) {
      store.delete(key);
    },
    setItem(key, value) {
      store.set(key, String(value));
    },
  };
}

let testQueryClient: QueryClient;

describe("ConversationsPage returning to the browse view", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    testQueryClient = new QueryClient({
      defaultOptions: {
        queries: { gcTime: 0, retry: false, staleTime: 60_000 },
      },
    });
    localStorage.removeItem("assetiweave.locale");
    window.scrollTo = vi.fn();
    stubLayout();
    listConversationAdaptersMock.mockReset().mockResolvedValue([adapter]);
    listConversationSessionsMock
      .mockReset()
      .mockResolvedValue(sessionListItems());
    listWebRecordSessionsMock.mockReset().mockResolvedValue([]);
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (sessionId: string) =>
        sessionDetail(sessionId),
      );
    getWebRecordSessionMock
      .mockReset()
      .mockImplementation(async (sessionId: string) =>
        webSessionDetail(sessionId),
      );
  });

  afterEach(() => {
    resetWorkspaceUiStores();
    cleanup();
    testQueryClient.clear();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  it("keeps the session list mounted with its scroll offset across the detail round trip", async () => {
    renderPage();

    const firstCard = await screen.findByRole("button", {
      name: "Open session Alpha 01",
    });
    const listSurface = firstCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    expect(listSurface).toBeTruthy();
    listSurface.scrollTop = 400;
    fireEvent.scroll(listSurface, { target: { scrollTop: 400 } });
    const cardAtOffset = await waitFor(() => {
      const cards = within(listSurface).getAllByRole("button", {
        name: /^Open session /,
      });
      expect(cards.length).toBeGreaterThan(0);
      return cards[0]!;
    });

    fireEvent.click(cardAtOffset);
    const backButton = await screen.findByRole("button", {
      name: "Back to apps / sessions",
    });
    fireEvent.click(backButton);

    const returnedCard = await screen.findByRole("button", {
      name: "Open session Alpha 05",
    });
    const returnedSurface = returnedCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    expect(returnedSurface.isConnected).toBe(true);
    expect(returnedSurface).toBe(listSurface);
    expect(returnedSurface.scrollTop).toBe(400);
  }, 20_000);

  it("restores the browse list scroll offset after leaving and returning to the page", async () => {
    const view = renderPage();

    const firstCard = await screen.findByRole("button", {
      name: "Open session Alpha 01",
    });
    const listSurface = firstCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    listSurface.scrollTop = 640;
    fireEvent.scroll(listSurface, { target: { scrollTop: 640 } });

    view.unmount();

    // 路由级切走再切回：滚动位置由 UI Store 保活，重新挂载后恢复一次。
    renderPage();
    await waitFor(() => {
      const restored = Array.from(
        document.querySelectorAll("[data-render-safe-scroll-surface]"),
      )
        .map((element) => element as HTMLElement)
        .find((element) =>
          element.querySelector('[aria-label^="Open session"]'),
        );
      expect(restored).toBeTruthy();
      expect(restored).not.toBe(listSurface);
      expect(restored?.scrollTop).toBe(640);
    });
  }, 20000);

  it("keeps the web record cards queryable and the scroll offset on return", async () => {
    listConversationAdaptersMock.mockResolvedValue([webAdapter]);
    listWebRecordSessionsMock.mockResolvedValue(webSessionListItems());

    renderPage("web");

    const firstCard = await screen.findByRole("button", {
      name: "Open session Web 01",
    });
    const listSurface = firstCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    expect(listSurface).toBeTruthy();
    // web 记录浏览只有应用与会话两列，不出现项目列。
    expect(
      screen.queryByRole("button", { name: /^Select project folder / }),
    ).toBeNull();

    listSurface.scrollTop = 400;
    fireEvent.scroll(listSurface, { target: { scrollTop: 400 } });
    const cardAtOffset = await waitFor(() => {
      const cards = within(listSurface).getAllByRole("button", {
        name: /^Open session Web /,
      });
      expect(cards.length).toBeGreaterThan(0);
      return cards[0]!;
    });

    fireEvent.click(cardAtOffset);
    fireEvent.click(
      await screen.findByRole("button", { name: "Back to apps / sessions" }),
    );

    const returnedCard = await screen.findByRole("button", {
      name: "Open session Web 05",
    });
    const returnedSurface = returnedCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    expect(returnedSurface).toBe(listSurface);
    expect(returnedSurface.scrollTop).toBe(400);
    expect(
      within(returnedSurface).getAllByRole("button", {
        name: /^Open session Web /,
      }).length,
    ).toBeGreaterThan(0);
  }, 30_000);

  it("syncs the collapsible header with scrollTop on return and reveals it when returning to the top", async () => {
    renderPage();

    const pageHeading = { name: "Conversation Browser" };
    const firstCard = await screen.findByRole("button", {
      name: "Open session Alpha 01",
    });
    const listSurface = firstCard.closest(
      "[data-render-safe-scroll-surface]",
    ) as HTMLElement;
    expect(screen.getByRole("heading", pageHeading)).toBeTruthy();

    listSurface.scrollTop = 400;
    fireEvent.scroll(listSurface, { target: { scrollTop: 400 } });
    // 收起后标题必须离开可访问树，但仍留在 DOM 里（不是被卸载）。
    expect(screen.queryByRole("heading", pageHeading)).toBeNull();
    expect(
      screen.getByRole("heading", { ...pageHeading, hidden: true }),
    ).toBeTruthy();

    fireEvent.click(firstCard);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Back to apps / sessions",
      }),
    );

    // 详情页在顶部打开时页头曾重新展开；回到仍停在 400px 的浏览列表时，
    // active=true 触发 syncScrollSource，页头立即同步回与当前位置一致的收起态。
    await waitFor(() =>
      expect(screen.queryByRole("heading", pageHeading)).toBeNull(),
    );

    // 触顶显露语义：列表中途小幅回拉（395px）不会突兀弹回；滚回顶部（<= 10px）才展开。
    act(() => {
      listSurface.scrollTop = 395;
      fireEvent.scroll(listSurface, { target: { scrollTop: 395 } });
    });
    expect(screen.queryByRole("heading", pageHeading)).toBeNull();

    act(() => {
      listSurface.scrollTop = 0;
      fireEvent.scroll(listSurface, { target: { scrollTop: 0 } });
    });
    expect(screen.getByRole("heading", pageHeading)).toBeTruthy();
  });

  it("keeps the app and project selection and can reopen the same session after returning", async () => {
    renderPage();

    const betaProject = await screen.findByRole("button", {
      name: "Select project folder /repo/beta",
    });
    fireEvent.click(betaProject);
    expect(betaProject.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("heading", { name: "/repo/beta" })).toBeTruthy();

    const betaCard = await screen.findByRole("button", {
      name: "Open session Beta 01",
    });
    fireEvent.click(betaCard);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Back to apps / sessions",
      }),
    );

    expect(
      screen
        .getByRole("button", { name: "Select app Codex" })
        .getAttribute("aria-pressed"),
    ).toBe("true");
    expect(
      screen
        .getByRole("button", { name: "Select project folder /repo/beta" })
        .getAttribute("aria-pressed"),
    ).toBe("true");
    expect(screen.getByRole("heading", { name: "/repo/beta" })).toBeTruthy();

    const reopenedCard = await screen.findByRole("button", {
      name: "Open session Beta 01",
    });
    fireEvent.click(reopenedCard);

    expect(
      await screen.findByRole("button", {
        name: "Back to apps / sessions",
      }),
    ).toBeTruthy();
    expect(getConversationSessionMock).toHaveBeenCalledWith("beta-session-1");
  });

  it("returns from a drilled-down subagent session without leaving page state behind", async () => {
    renderPage();

    const parentCard = await screen.findByRole("button", {
      name: "Open session Alpha 01",
    });
    fireEvent.click(parentCard);

    fireEvent.click(
      (
        await screen.findAllByRole("button", {
          name: /^View subagent session/,
        })
      )[0]!,
    );
    await screen.findByRole("button", {
      name: /^Back to parent .+ · #1$/,
    });

    // 下钻子代理后主返回按钮会先回父会话，这里改用次级「会话列表」直接回浏览视图。
    fireEvent.click(screen.getByRole("button", { name: "Sessions" }));

    const returnedCard = await screen.findByRole("button", {
      name: "Open session Alpha 01",
    });
    expect(
      returnedCard.closest("[data-render-safe-scroll-surface]"),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: /^View subagent session/ }),
    ).toBeNull();
    // 游离子会话的顶栏面包屑与正文传送门都只属于详情视图，返回浏览态后不得残留。
    expect(
      screen.queryByRole("button", { name: /^Back to parent .+ · #1$/ }),
    ).toBeNull();
    expect(document.querySelector("[data-subagent-portal]")).toBeNull();

    // 重新打开父会话：必须回到父会话自己的视图，不带任何上一次下钻的面包屑。
    fireEvent.click(returnedCard);
    await screen.findByRole("button", { name: "Back to apps / sessions" });
    await waitFor(() =>
      expect(document.querySelector("[data-subagent-portal]")).not.toBeNull(),
    );
    expect(
      screen.queryByRole("button", { name: /^Back to parent .+ · #1$/ }),
    ).toBeNull();
  }, 30_000);
});

function renderPage(recordKind: "session" | "web" = "session") {
  return render(
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider>
        <ConversationsPage
          appShortcuts={[]}
          onManualOpen={vi.fn()}
          onNotify={vi.fn()}
          onNotifyError={vi.fn()}
          onOpenSettings={vi.fn()}
          recordKind={recordKind}
        />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

/** jsdom 没有布局：给滚动容器一个稳定的有界视口，虚拟化才会真正生效。 */
function stubLayout() {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    // 只有滚动面才有有界视口；其它元素保持 0，避免“视口有效”变成在验证桩本身。
    get(this: HTMLElement) {
      return this.hasAttribute("data-render-safe-scroll-surface") ? 640 : 0;
    },
  });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 1200,
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get: () => 132,
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly callback: ResizeObserverCallback;
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback;
      }
      observe(target: Element) {
        if (!target.hasAttribute("data-render-safe-scroll-surface")) return;
        queueMicrotask(() =>
          this.callback(
            [
              {
                target,
                contentRect: {
                  height: (target as HTMLElement).clientHeight,
                  width: (target as HTMLElement).clientWidth,
                },
              } as ResizeObserverEntry,
            ],
            this as unknown as ResizeObserver,
          ),
        );
      }
      unobserve() {}
      disconnect() {}
    },
  );
}

const adapter: ConversationAdapter = {
  capabilities: ["probe", "read_session"],
  content_hash: "adapter-hash",
  created_at: now,
  enabled: true,
  executable_path: "/tmp/codex-adapter",
  id: "codex",
  input_kinds: ["directory"],
  kind: "external",
  manifest_path: "/tmp/codex-adapter.json",
  name: "Codex",
  protocol_version: 1,
  trust_state: "trusted",
  trusted_hash: "adapter-hash",
  updated_at: now,
  version: "0.1.0",
};

function sessionListItems(): ConversationSessionListItem[] {
  const beta: ConversationSessionListItem[] = [1, 2].map((index) => ({
    adapter_id: "codex",
    created_at: now,
    external_id: `beta-${index}`,
    id: `beta-session-${index}`,
    imported_at: now,
    missing: false,
    project_path: "/repo/beta",
    source_id: "codex-live",
    title: `Beta 0${index}`,
    turn_count: 1,
    updated_at: now,
  }));
  return [
    ...beta,
    ...Array.from({ length: SESSION_COUNT }, (_, index) => ({
      adapter_id: "codex",
      created_at: now,
      external_id: `alpha-${index + 1}`,
      id: `alpha-session-${index + 1}`,
      imported_at: now,
      missing: false,
      project_path: "/repo/alpha",
      source_id: "codex-live",
      title: `Alpha ${String(index + 1).padStart(2, "0")}`,
      turn_count: 1,
      updated_at: now,
    })),
  ];
}

const webAdapter: ConversationAdapter = {
  ...adapter,
  capabilities: ["web_records"],
  content_hash: "web-adapter-hash",
  executable_path: "/tmp/chatgpt-web-adapter",
  id: "chatgpt-web",
  manifest_path: "/tmp/chatgpt-web-adapter.json",
  name: "ChatGPT Web",
  trusted_hash: "web-adapter-hash",
};

function webSessionListItems(): ConversationSessionListItem[] {
  return Array.from({ length: SESSION_COUNT }, (_, index) => ({
    adapter_id: "chatgpt-web",
    created_at: now,
    external_id: `web-${index + 1}`,
    id: `web-session-${index + 1}`,
    imported_at: now,
    missing: false,
    project_path: null,
    source_id: "chatgpt-web-live",
    title: `Web ${String(index + 1).padStart(2, "0")}`,
    turn_count: 1,
    updated_at: now,
  }));
}

function webSessionDetail(sessionId: string): ConversationSessionDetail {
  const session = webSessionListItems().find((item) => item.id === sessionId);
  return {
    session: session ?? webSessionListItems()[0]!,
    turns: [plainTurnDetail(sessionId)],
  };
}

function sessionDetail(sessionId: string): ConversationSessionDetail {
  if (sessionId === CHILD_SESSION_ID) return childSessionDetail();
  const session = sessionListItems().find((item) => item.id === sessionId);
  return {
    session: session ?? sessionListItems()[0]!,
    turns:
      sessionId === PARENT_SESSION_ID
        ? [parentTurnWithSubagent()]
        : [plainTurnDetail(sessionId)],
  };
}

function plainTurnDetail(sessionId: string): ConversationTurnDetail {
  return {
    parts: [],
    projected_content_nodes: [],
    turn: {
      id: `turn-${sessionId}`,
      imported_at: now,
      prompt: `Prompt of ${sessionId}`,
      session_id: sessionId,
      started_at: now,
      title: `Turn of ${sessionId}`,
      turn_index: 0,
    },
  };
}

function parentTurnWithSubagent(): ConversationTurnDetail {
  const turn = {
    id: "parent-turn-1",
    imported_at: now,
    process: JSON.stringify({
      items: [
        {
          content: CHILD_SESSION_ID,
          kind: "subagent",
          label: "Explore child",
          seq: 0,
          status: "completed",
          summary: "child summary",
        },
      ],
    }),
    prompt: "Parent prompt",
    session_id: PARENT_SESSION_ID,
    started_at: now,
    title: "Parent turn",
    turn_index: 0,
  };
  return {
    parts: [
      {
        content_card: {
          kind: "answer",
          renderer: "markdown" as const,
          schema_version: 1,
          semantic_role: "answer",
        },
        id: "parent-answer",
        kind: "text" as const,
        part_index: 0,
        role: "assistant" as const,
        text: "Parent answer.",
        turn_id: "parent-turn-1",
      },
      {
        content_card: {
          kind: "claude-code.subagent",
          renderer: "subagent_tree" as const,
          schema_version: 1,
          semantic_role: "subagent",
        },
        id: "parent-anchor",
        kind: "subagent" as const,
        metadata_json: JSON.stringify({
          agent_role: "Explore",
          child_session_id: CHILD_SESSION_ID,
          status: "completed",
          step_count: 4,
          title: "Explore child",
        }),
        part_index: 1,
        role: "assistant" as const,
        text: "child prompt",
        turn_id: "parent-turn-1",
      },
    ],
    projected_content_nodes: [
      {
        command_label: null,
        content: "Parent answer.",
        cwd: null,
        exit_code: null,
        language: null,
        legacy_anchor_ids: [],
        locator: {
          node_order: 0,
          part_id: "parent-answer",
          turn_id: "parent-turn-1",
        },
        node_id: "parent-answer-node",
        node_order: 0,
        node_type: "answer",
        part_id: "parent-answer",
        part_order: 0,
        renderer: "markdown",
        role: "assistant",
        semantic_role: "answer",
        source_execution_id: null,
        status: null,
        translated_content: null,
        turn_id: "parent-turn-1",
        turn_order: 0,
      },
    ],
    turn,
  };
}

function childSessionDetail(): ConversationSessionDetail {
  return {
    session: {
      adapter_id: "codex",
      created_at: now,
      execution_origin: "subagent",
      execution_purpose: JSON.stringify({
        agent_role: "Explore",
        parent_session_id: PARENT_SESSION_ID,
        spawn_anchor: { turn_index: 0 },
      }),
      external_id: CHILD_SESSION_ID,
      id: CHILD_SESSION_ID,
      imported_at: now,
      missing: false,
      project_path: "/repo/alpha",
      source_id: "codex-live",
      title: "Child session",
      updated_at: now,
      user_visible: false,
    },
    turns: [plainTurnDetail(CHILD_SESSION_ID)],
  };
}
