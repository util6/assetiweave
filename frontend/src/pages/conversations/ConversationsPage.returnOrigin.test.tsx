/* @vitest-environment jsdom */
import type {
  ConversationSessionDetail,
  ConversationTurnDetail,
} from "../../types";

import {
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
  ConversationSearchHit,
  ConversationSessionListItem,
} from "../../types";
import { ConversationsPage } from "./ConversationsPage";
import { getHitKey } from "../../components/conversations/ConversationSearchDialog";
import type { ConversationNavigationTarget } from "../../router/navigationTargets";

const getConversationSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const searchHarness = vi.hoisted(() => ({
  enabled: false,
  hits: [] as ConversationSearchHit[],
}));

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

vi.mock("../../app/backgroundTasks/ConversationSearchProvider", async () => {
  const React = await vi.importActual<typeof import("react")>("react");
  return {
    ConversationSearchProvider: ({ children }: { children: unknown }) =>
      children,
    useOptionalConversationSearch: () => {
      const [dialogOpen, setDialogOpen] = React.useState(false);
      if (!searchHarness.enabled) return null;
      return {
        activeTask: null,
        cancelActiveSearch: async () => {},
        clearLastError: () => {},
        committedAdapterId: null,
        committedCardKinds: [],
        committedIncludesPrompts: true,
        committedQuery: "config",
        committedRecordKind: "session",
        committedSemanticRoles: [],
        confirmConflictReplace: async () => {},
        dialogOpen,
        dismissConflictKeepWaiting: () => {},
        getTaskRecordKind: () => "session",
        lastError: null,
        loadMore: async () => {},
        loading: false,
        loadingMore: false,
        openResultForTask: async () => {},
        pendingConflict: null,
        result: {
          cardKinds: ["answer"],
          hits: searchHarness.hits,
          includePrompts: true,
          query: "config",
          recordKind: "session",
          semanticRoles: [],
          totalCount: searchHarness.hits.length,
        },
        setDialogOpen,
        submitSearch: async () => {},
      };
    },
  };
});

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
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
  };
});

const now = "2026-11-09T00:00:00Z";
const PARENT_SESSION_ID = "alpha-session-1";
const OTHER_SESSION_ID = "alpha-session-2";
const CHILD_SESSION_ID = "child-session-1";

configure({ asyncUtilTimeout: 5_000 });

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
let onReturnToMemory: ReturnType<
  typeof vi.fn<(subNavId: "recent" | "recall") => void>
>;

describe("ConversationsPage return origin stack", () => {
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
    searchHarness.enabled = false;
    searchHarness.hits = [];
    onReturnToMemory = vi.fn<(subNavId: "recent" | "recall") => void>();
    listConversationAdaptersMock.mockReset().mockResolvedValue([adapter]);
    listConversationSessionsMock
      .mockReset()
      .mockResolvedValue(sessionListItems());
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (sessionId: string) =>
        sessionDetail(sessionId),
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

  it("keeps the normal list entry back label and returns to the browser view", async () => {
    renderPage();
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 02" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Back to apps / sessions" }),
    );
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
    expect(onReturnToMemory).not.toHaveBeenCalled();
    // 栈顶为 browser 时不出现次级「会话列表」逃生口。
    expect(screen.queryByRole("button", { name: "Sessions" })).toBeNull();
  });

  it("returns to the originating memory sub-page when the deep link came from memory", async () => {
    renderPage({
      navigationTarget: {
        nonce: "mem-recent",
        recordKind: "session",
        sessionId: OTHER_SESSION_ID,
        returnOrigin: { kind: "memory", subNavId: "recent" },
      },
    });

    fireEvent.click(
      await screen.findByRole("button", { name: "Back to Recent Memory" }),
    );

    await waitFor(() =>
      expect(onReturnToMemory).toHaveBeenCalledWith("recent"),
    );
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
  });

  it("reopens the search dialog with the previously opened hit highlighted", async () => {
    searchHarness.enabled = true;
    const hitOne = searchHit(OTHER_SESSION_ID, "s2-block-1", "s2-turn-1");
    const hitTwo = searchHit(PARENT_SESSION_ID, "s1-block-1", "s1-turn-1");
    searchHarness.hits = [hitOne, hitTwo];

    renderPage();

    await screen.findByRole("button", { name: "Open session Alpha 01" });
    fireEvent.keyDown(window, { key: "k", metaKey: true });

    const searchbox = await screen.findByRole("searchbox");
    // 打开对话框 → 下移到第二个命中 → Enter 打开它。
    fireEvent.keyDown(searchbox, { key: "ArrowDown" });
    fireEvent.keyDown(searchbox, { key: "Enter" });

    fireEvent.click(
      await screen.findByRole("button", { name: "Back to Search Results" }),
    );

    await screen.findByRole("searchbox");
    const preferredKey = getHitKey(hitTwo);
    await waitFor(() => {
      const active = document.querySelector(
        `[data-hit-key="${preferredKey}"] button[aria-selected="true"]`,
      );
      expect(active).not.toBeNull();
    });
  });

  it("walks memory -> parent -> subagent back one layer at a time", async () => {
    renderPage({
      navigationTarget: {
        nonce: "mem-parent",
        recordKind: "session",
        sessionId: PARENT_SESSION_ID,
        returnOrigin: { kind: "memory", subNavId: "recent" },
      },
    });

    // 父会话详情渲染出子代理传送门，点击下钻。
    fireEvent.click(
      (
        await screen.findAllByRole("button", {
          name: /^View subagent session/,
        })
      )[0]!,
    );
    await screen.findByRole("button", { name: /^Back to parent .+ · #1$/ });

    // 第一层返回：回到父会话（内容区面包屑消失），不触发记忆回跳。
    fireEvent.click(
      screen.getByRole("button", { name: "Back to Parent Session" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: /^Back to parent .+ · #1$/ }),
      ).toBeNull(),
    );
    expect(onReturnToMemory).not.toHaveBeenCalled();

    // 第二层返回：回到记忆最近页。
    fireEvent.click(
      screen.getByRole("button", { name: "Back to Recent Memory" }),
    );
    await waitFor(() =>
      expect(onReturnToMemory).toHaveBeenCalledWith("recent"),
    );
  });

  it("shows the secondary sessions button only off the browser floor and returns to the browser", async () => {
    renderPage({
      navigationTarget: {
        nonce: "mem-other",
        recordKind: "session",
        sessionId: OTHER_SESSION_ID,
        returnOrigin: { kind: "memory", subNavId: "recall" },
      },
    });

    const sessionsButton = await screen.findByRole("button", {
      name: "Sessions",
    });
    fireEvent.click(sessionsButton);
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Sessions" })).toBeNull();
    expect(onReturnToMemory).not.toHaveBeenCalled();
  });

  it("triggers back via Alt+ArrowLeft in detail and ignores it while the dialog is open", async () => {
    const { container } = renderPage();
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 02" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    // 打开搜索弹窗后，弹窗会把背景设为 aria-hidden，返回快捷键不应生效。
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    await screen.findByRole("searchbox");
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    expect(
      container.querySelector('button[aria-label="Back to apps / sessions"]'),
    ).not.toBeNull();
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("searchbox")).toBeNull());

    // 弹窗关闭后，Alt+ArrowLeft 正常回到浏览视图。
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
    expect(
      container.querySelector('button[aria-label="Back to apps / sessions"]'),
    ).toBeNull();
  });

  it("triggers the same back path via Meta+[ and ignores the un-specced Ctrl+[", async () => {
    const { container } = renderPage();
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 02" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    // Ctrl+[ 不在 Spec 范围内（只允许 Alt+ArrowLeft / Meta+[），不应生效。
    fireEvent.keyDown(window, { key: "[", ctrlKey: true });
    expect(
      container.querySelector('button[aria-label="Back to apps / sessions"]'),
    ).not.toBeNull();

    fireEvent.keyDown(window, { key: "[", metaKey: true });
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
    expect(
      container.querySelector('button[aria-label="Back to apps / sessions"]'),
    ).toBeNull();
  });

  it("ignores Alt+ArrowLeft while the caret sits in a text field", async () => {
    const { container } = renderPage();
    fireEvent.click(
      await screen.findByRole("button", { name: "Open session Alpha 02" }),
    );
    await screen.findByRole("button", { name: "Back to apps / sessions" });

    const textarea = document.createElement("textarea");
    document.body.appendChild(textarea);

    // 焦点在输入框/文本域时，浏览器自带的「按词移动」优先，不应触发返回。
    fireEvent.keyDown(textarea, { key: "ArrowLeft", altKey: true });
    expect(
      container.querySelector('button[aria-label="Back to apps / sessions"]'),
    ).not.toBeNull();

    // 同一次按键派发在 body 上（无输入焦点）就必须生效。
    fireEvent.keyDown(document.body, { key: "ArrowLeft", altKey: true });
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
    textarea.remove();
  });

  it("returns to Memory Recall when the deep link came from recall", async () => {
    renderPage({
      navigationTarget: {
        nonce: "mem-recall",
        recordKind: "session",
        sessionId: OTHER_SESSION_ID,
        returnOrigin: { kind: "memory", subNavId: "recall" },
      },
    });

    fireEvent.click(
      await screen.findByRole("button", { name: "Back to Memory Recall" }),
    );

    await waitFor(() =>
      expect(onReturnToMemory).toHaveBeenCalledWith("recall"),
    );
    expect(
      await screen.findByRole("button", { name: "Open session Alpha 01" }),
    ).toBeTruthy();
  });
});

function renderPage(
  props: { navigationTarget?: ConversationNavigationTarget | null } = {},
): ReturnType<typeof render> {
  return render(
    <QueryClientProvider client={testQueryClient}>
      <I18nProvider>
        <ConversationsPage
          appShortcuts={[]}
          navigationTarget={props.navigationTarget ?? null}
          onManualOpen={vi.fn()}
          onNotify={vi.fn()}
          onNotifyError={vi.fn()}
          onOpenSettings={vi.fn()}
          onReturnToMemory={onReturnToMemory}
          recordKind="session"
        />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function searchHit(
  sessionId: string,
  blockId: string,
  turnId: string,
): ConversationSearchHit {
  const session = sessionListItems().find((item) => item.id === sessionId)!;
  return {
    block_id: blockId,
    card_type: "answer",
    part_id: `${blockId}-part`,
    turn_index: 0,
    prompt_title: "config",
    score: 10,
    session,
    snippet: "answer snippet",
    turn_id: turnId,
  };
}

/** jsdom 没有布局：给滚动容器一个稳定的有界视口，虚拟化才会真正生效。 */
function stubLayout() {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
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
  return Array.from({ length: 4 }, (_, index) => ({
    adapter_id: "codex",
    created_at: now,
    external_id: `alpha-${index + 1}`,
    id: `alpha-session-${index + 1}`,
    imported_at: now,
    missing: false,
    project_path: "/repo/alpha",
    source_id: "codex-live",
    title: `Alpha 0${index + 1}`,
    turn_count: 1,
    updated_at: now,
  }));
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
    id: "s1-turn-1",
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
        turn_id: "s1-turn-1",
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
        turn_id: "s1-turn-1",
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
          turn_id: "s1-turn-1",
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
        turn_id: "s1-turn-1",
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
