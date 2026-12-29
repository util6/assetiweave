/* @vitest-environment jsdom */
import type { ReactNode } from "react";
import {
  act,
  cleanup,
  configure,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { TooltipProvider } from "../../components/ui/tooltip";
import { AppRouter } from "../../router/AppRouter";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import type {
  ConversationAdapter,
  ConversationContentNode,
  ConversationSearchHit,
  ConversationSessionDetail,
  ConversationSessionListItem,
  ConversationTurnDetail,
} from "../../types";
import {
  TURN_JUMP_HIGHLIGHT_DURATION_MS,
  useTurnJumpStore,
} from "./turnJumpStore";

configure({ asyncUtilTimeout: 5_000 });

const now = "2026-12-20T00:00:00Z";
const MAIN_SESSION_ID =
  "conversation-session-1111222233334444555566667777888899990000aaaabbbbccccdddd";
const MAIN_SHORT_ID = "11112222";
const OFF_PAGE_SESSION_ID =
  "conversation-session-9999888877776666555544443333222211110000eeeebbbbccccdddd";
const OFF_PAGE_SHORT_ID = "99998888";
const CHILD_SESSION_ID =
  "conversation-session-ccccdddd1111222233334444555566667777888899990000aaaabbbb";

const getConversationSessionMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const listSkillOverviewMock = vi.hoisted(() => vi.fn());
const listSkillSessionsMock = vi.hoisted(() => vi.fn());
const getRecentMemorySnapshotMock = vi.hoisted(() => vi.fn());
const saveNavigationModelMock = vi.hoisted(() => vi.fn());
const searchHarness = vi.hoisted(() => ({
  enabled: false,
  hits: [] as ConversationSearchHit[],
}));
const navigationModelRef = vi.hoisted(() => ({
  current: {
    version: 1,
    activeHeaderTabId: "conversations",
    activeSubNavId: "skill-invocations",
    headerTabs: [
      { id: "skills", label: "Skills", enabled: true },
      { id: "conversations", label: "Conversations", enabled: true },
      { id: "memory", label: "Memory", enabled: true },
    ],
    secondaryRailItems: [],
    subNavItems: {
      skills: [{ id: "overview", label: "Overview", enabled: true }],
      conversations: [
        { id: "sessions", label: "Sessions", enabled: true },
        { id: "web-records", label: "Web Records", enabled: true },
        { id: "skill-invocations", label: "Skill Invocations", enabled: true },
      ],
      memory: [
        { id: "recent", label: "Recent", enabled: true },
        { id: "recall", label: "Recall", enabled: true },
      ],
    },
  },
}));

vi.mock("../../layouts/app/AppLayout", () => ({
  AppLayout: ({ children }: { children: ReactNode }) => <main>{children}</main>,
}));

vi.mock("../../app/updates/AppUpdateDialog", () => ({
  AppUpdateDialog: () => null,
}));

vi.mock("../../app/updates/AppUpdateProvider", () => ({
  useAppUpdater: () => ({
    checkForUpdates: vi.fn(),
    openDialog: vi.fn(),
    state: { status: "idle" },
  }),
}));

vi.mock("../../app/backgroundTasks/SkillBackupProvider", () => ({
  useSkillBackup: () => ({ task: null }),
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

vi.mock("../../app/backgroundTasks/MemoryTaskProvider", () => ({
  useMemoryTasks: () => ({
    tasks: [],
    activeTask: null,
    startTask: vi.fn(),
    cancelTask: vi.fn(),
    retryTask: vi.fn(),
  }),
  MemoryTaskProvider: ({ children }: { children: unknown }) => children,
}));

vi.mock("../../services/skills/skills", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/skills/skills")
  >("../../services/skills/skills");
  return {
    ...actual,
    listSkillLocalPathRemappings: vi.fn().mockResolvedValue([]),
  };
});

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
        committedQuery: "needle",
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
          cardKinds: ["codex.answer"],
          hits: searchHarness.hits,
          includePrompts: true,
          query: "needle",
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

vi.mock("../../hooks/catalog/useCatalogController", () => ({
  useCatalogController: () => ({
    appShortcuts: [],
    assetMountStatuses: {},
    assets: [],
    applyAssetUpdate: vi.fn(),
    deferNavigationModelSave: saveNavigationModelMock,
    expandedIds: new Set<string>(),
    focusAsset: vi.fn(),
    groups: [],
    navigationModel: navigationModelRef.current,
    profiles: [],
    query: "",
    refreshMountStatus: vi.fn(),
    refreshOverview: vi.fn().mockResolvedValue(undefined),
    refreshProfiles: vi.fn(),
    removeAsset: vi.fn(),
    revealPath: vi.fn(),
    saveAppShortcuts: vi.fn(),
    saveNavigationModel: saveNavigationModelMock,
    setMountProfiles: vi.fn(),
    setQuery: vi.fn(),
    sources: [],
    toggleAsset: vi.fn(),
    toggleMountProfile: vi.fn(),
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
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
    listConversationSkillInvocationOverview: listSkillOverviewMock,
    listConversationSkillInvocationSessions: listSkillSessionsMock,
  };
});

vi.mock("../../services/memory", async () => {
  const actual = await vi.importActual<typeof import("../../services/memory")>(
    "../../services/memory",
  );
  return {
    ...actual,
    getRecentMemorySnapshot: getRecentMemorySnapshotMock,
    listMemoryProjectStates: vi.fn().mockResolvedValue([]),
  };
});

const adapter: ConversationAdapter = {
  id: "codex",
  name: "Codex",
  kind: "external",
  version: "1.0.0",
  enabled: true,
  trust_state: "trusted",
  capabilities: ["read"],
  input_kinds: ["file"],
  protocol_version: 2,
  manifest_path: "/tmp/codex.json",
  created_at: now,
  updated_at: now,
};

function makeNode(
  turnId: string,
  nodeId: string,
  text: string,
  nodeType = "codex.answer",
  semanticRole = "answer",
  renderer: ConversationContentNode["renderer"] = "plain",
): ConversationContentNode {
  return {
    node_id: nodeId,
    node_type: nodeType,
    part_id: nodeId,
    turn_id: turnId,
    turn_order: 0,
    part_order: 0,
    node_order: 0,
    renderer,
    role: "assistant",
    legacy_anchor_ids: [],
    content: text,
    semantic_role: semanticRole,
    locator: { node_order: 0, part_id: nodeId, turn_id: turnId },
  };
}

function makeTurn(
  sessionId: string,
  index: number,
  options: {
    prompt?: string;
    promptKind?: "human" | "system";
    model?: string;
    empty?: boolean;
    extraCardCount?: number;
    answerText?: string;
    answerRenderer?: ConversationContentNode["renderer"];
  } = {},
): ConversationTurnDetail {
  const turnId = `turn-${sessionId}-${index}`;
  const nodes: ConversationContentNode[] = [];
  if (!options.empty) {
    const extraCount = options.extraCardCount ?? 0;
    for (let i = 0; i < extraCount; i += 1) {
      nodes.push(
        makeNode(
          turnId,
          `${turnId}-card-${i}`,
          `Card ${i} content`,
          "codex.answer",
          "answer",
        ),
      );
    }
    nodes.push(
      makeNode(
        turnId,
        `${turnId}-answer`,
        options.answerText ?? `Answer for turn ${index}`,
        "codex.answer",
        "answer",
        options.answerRenderer,
      ),
    );
  }
  return {
    turn: {
      id: turnId,
      session_id: sessionId,
      turn_index: index,
      title: `Turn ${index} title`,
      prompt: options.prompt ?? `Prompt for turn ${index}`,
      prompt_kind: options.promptKind === "system" ? "system" : undefined,
      model: options.model ?? "gpt-5",
      started_at: now,
      imported_at: now,
    },
    parts: options.empty
      ? []
      : nodes.map((node, partIndex) => ({
          id: node.node_id,
          turn_id: turnId,
          part_index: partIndex,
          role: "assistant",
          kind: "text",
          text: node.content ?? "",
        })),
    projected_content_nodes: nodes,
  };
}

function makeDetail(
  sessionId: string,
  shortId: string,
  turns: ConversationTurnDetail[],
  options: {
    executionOrigin?: "user" | "subagent";
    title?: string;
  } = {},
): ConversationSessionDetail {
  return {
    session: {
      id: sessionId,
      source_id: "src-1",
      adapter_id: "codex",
      external_id: sessionId,
      title: options.title ?? `Session ${shortId}`,
      project_path: "/repo",
      started_at: now,
      updated_at: now,
      source_locator: `/tmp/${shortId}.jsonl`,
      missing: false,
      created_at: now,
      imported_at: now,
      execution_origin: options.executionOrigin ?? "user",
      user_visible: options.executionOrigin !== "subagent",
    },
    short_id: shortId,
    turns,
  };
}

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

function renderApp() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: { gcTime: 0, retry: false, staleTime: 60_000 },
    },
  });
  const result = render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider>
        <TooltipProvider>
          <AppRouter />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
  return { ...result, queryClient };
}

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

describe("turnJump cross-seam integration matrix", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
    window.scrollTo = vi.fn();
    Element.prototype.scrollIntoView = vi.fn();
    stubLayout();
    searchHarness.enabled = false;
    searchHarness.hits = [];
    saveNavigationModelMock.mockReset();
    listConversationAdaptersMock.mockReset().mockResolvedValue([adapter]);
    // 故意模拟目录为空（或被分页/搜索挡住），证明跳转与目录列表彻底解耦。
    listConversationSessionsMock.mockReset().mockResolvedValue([]);
    listSkillOverviewMock.mockReset().mockResolvedValue({
      skills: [
        {
          skill_id: "skill-1",
          skill_name: "tdd",
          slug: "tdd",
          source_id: "src-a",
          source_name: "Repo A",
          origin_type: "git_repo",
          display_path: "skills/tdd/SKILL.md",
          git_remote_url: "github.com/util6/repo-a",
          turn_count: 1,
          session_count: 1,
          ambiguous_turn_count: 0,
        },
      ],
      needs_remapping: [],
      total_turn_invocations: 1,
      total_invoked_skills: 1,
      total_needs_remapping: 0,
    });
    listSkillSessionsMock.mockReset().mockResolvedValue({
      items: [
        {
          session_id: OFF_PAGE_SESSION_ID,
          short_id: OFF_PAGE_SHORT_ID,
          title: "Off-page Skill Session",
          adapter_id: "codex",
          project_path: "/repo",
          updated_at: now,
          turn_count: 2,
          matched_turns: [
            {
              turn_id: `turn-${OFF_PAGE_SESSION_ID}-1`,
              turn_index: 1,
              prompt_preview: "Use /tdd on turn 1",
              mention_count: 1,
              attribution_status: "resolved" as const,
              started_at: now,
            },
          ],
        },
      ],
      total_sessions: 1,
      has_more: false,
      next_offset: null,
    });
    getRecentMemorySnapshotMock.mockReset().mockResolvedValue({
      status: "ready",
      latestAttemptTaskId: null,
      latestAttemptError: null,
      snapshot: {
        windowHours: 48,
        contentGeneratedAt: now,
        publishedAt: now,
        projects: [
          {
            projectKey: "assetiweave",
            projectTitle: "AssetIWeave",
            projectPath: "/repo",
            summary: "",
            noMaterialChange: false,
            latestActivityAt: now,
            sourceSessionCount: 1,
            items: [],
            topics: [
              {
                topicId: "topic-1",
                topic: "Turn Jump",
                updatedAt: now,
                nodes: [
                  {
                    id: `${OFF_PAGE_SHORT_ID}#T8`,
                    parentId: null,
                    parentSummary: null,
                    status: "unexplored",
                    label: "未探索分支",
                    summary: "Decoupled turn jump",
                    recordedAt: now,
                    sourceSessionId: OFF_PAGE_SHORT_ID,
                    turnIndex: 8,
                    sessionTitle: "Off-page Memory Session",
                    sourceAgent: "codex",
                    sessionAvailable: true,
                  },
                ],
              },
            ],
          },
        ],
      },
    });
  });

  afterEach(() => {
    resetWorkspaceUiStores();
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.clearAllMocks();
  });

  it("jumps from SkillInvocationsPage to an off-page session turn and back without losing target", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "skill-invocations";
    useConversationUiStore.getState().updateSlice("session", (s) => ({
      ...s,
      query: "unrelated-filter-query",
      selectedModelTagIds: ["tag-x"],
    }));

    const detail = makeDetail(OFF_PAGE_SESSION_ID, OFF_PAGE_SHORT_ID, [
      makeTurn(OFF_PAGE_SESSION_ID, 0),
      makeTurn(OFF_PAGE_SESSION_ID, 1, {
        prompt: "Target skill prompt on turn 1",
        answerText: "Target skill answer on turn 1",
      }),
    ]);
    getConversationSessionMock.mockReset().mockResolvedValue(detail);

    renderApp();

    const jumpBtn = await screen.findByRole("button", { name: /跳转到该轮次/ });
    fireEvent.click(jumpBtn);

    expect(
      await screen.findByText("Target skill prompt on turn 1"),
    ).toBeTruthy();
    expect(useConversationUiStore.getState().slices.session.query).toBe(
      "unrelated-filter-query",
    );
    expect(getConversationSessionMock).toHaveBeenCalledWith(
      OFF_PAGE_SESSION_ID,
    );

    // 返回后原路退回 Skill 调用页，且目录筛选完好无损。
    fireEvent.click(await screen.findByRole("button", { name: /返回.*Skill/ }));
    expect(
      await screen.findByRole("button", { name: /跳转到该轮次/ }),
    ).toBeTruthy();
  });

  it("resolves 1-based T8 from Memory onto 0-based turn_index 7 (#8) in an exact 8-turn session without falling back to #1", async () => {
    navigationModelRef.current.activeHeaderTabId = "memory";
    navigationModelRef.current.activeSubNavId = "recent";

    const detail = makeDetail(
      OFF_PAGE_SESSION_ID,
      OFF_PAGE_SHORT_ID,
      Array.from({ length: 8 }, (_, idx) =>
        makeTurn(OFF_PAGE_SESSION_ID, idx, {
          prompt: `Memory turn prompt T${idx + 1}`,
          answerText: `Memory turn answer T${idx + 1}`,
        }),
      ),
    );
    getConversationSessionMock.mockReset().mockResolvedValue(detail);

    renderApp();

    const jumpBtn = await screen.findByRole("button", { name: /跳回 T8/ });
    fireEvent.click(jumpBtn);

    expect(await screen.findByText("Memory turn prompt T8")).toBeTruthy();
    expect(getConversationSessionMock).toHaveBeenCalledWith(OFF_PAGE_SHORT_ID);
    expect(
      useConversationUiStore.getState().slices.session.selectedSessionId,
    ).toBe(OFF_PAGE_SESSION_ID);
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${OFF_PAGE_SESSION_ID}-7`);
  });

  it("resolves 10-char collision-extended uppercase short ID from Memory onto T8 (#8) in a 10-turn session (not #9)", async () => {
    navigationModelRef.current.activeHeaderTabId = "memory";
    navigationModelRef.current.activeSubNavId = "recent";
    const extendedShortId = "9999888877".toUpperCase();

    getRecentMemorySnapshotMock.mockResolvedValueOnce({
      status: "ready",
      latestAttemptTaskId: null,
      latestAttemptError: null,
      snapshot: {
        windowHours: 48,
        contentGeneratedAt: now,
        publishedAt: now,
        projects: [
          {
            projectKey: "assetiweave",
            projectTitle: "AssetIWeave",
            projectPath: "/repo",
            summary: "",
            noMaterialChange: false,
            latestActivityAt: now,
            sourceSessionCount: 1,
            items: [],
            topics: [
              {
                topicId: "topic-1",
                topic: "Extended Short ID",
                updatedAt: now,
                nodes: [
                  {
                    id: `${extendedShortId}#T8`,
                    parentId: null,
                    parentSummary: null,
                    status: "unexplored",
                    label: "未探索分支",
                    summary: "Extended prefix jump",
                    recordedAt: now,
                    sourceSessionId: extendedShortId,
                    turnIndex: 8,
                    sessionTitle: "Extended ID Session",
                    sourceAgent: "codex",
                    sessionAvailable: true,
                  },
                ],
              },
            ],
          },
        ],
      },
    });

    const detail = makeDetail(
      OFF_PAGE_SESSION_ID,
      OFF_PAGE_SHORT_ID,
      Array.from({ length: 10 }, (_, idx) =>
        makeTurn(OFF_PAGE_SESSION_ID, idx, {
          prompt: `Ten-turn prompt #${idx + 1}`,
          answerText: `Ten-turn answer #${idx + 1}`,
        }),
      ),
    );
    getConversationSessionMock.mockReset().mockResolvedValue(detail);

    renderApp();

    const jumpBtn = await screen.findByRole("button", { name: /跳回 T8/ });
    fireEvent.click(jumpBtn);

    expect(await screen.findByText("Ten-turn prompt #8")).toBeTruthy();
    expect(getConversationSessionMock).toHaveBeenCalledWith(extendedShortId);
    expect(
      useConversationUiStore.getState().slices.session.selectedSessionId,
    ).toBe(OFF_PAGE_SESSION_ID);
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${OFF_PAGE_SESSION_ID}-7`);
  });

  it("jumps to subagent search hit preserving turn and block, and keeps empty turn selected", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";
    searchHarness.enabled = true;

    const childTurn0 = makeTurn(CHILD_SESSION_ID, 0, {
      prompt: "Child prompt 0",
      answerText: "Child answer 0",
    });
    const childTurn1 = makeTurn(CHILD_SESSION_ID, 1, {
      prompt: "Child prompt 1",
      answerText: "Child needle answer 1",
    });
    const childDetail = makeDetail(
      CHILD_SESSION_ID,
      "ccccdddd",
      [childTurn0, childTurn1],
      { executionOrigin: "subagent", title: "Subagent Worker" },
    );
    searchHarness.hits = [
      {
        record_kind: "session",
        source_id: "src-1",
        session: {
          id: CHILD_SESSION_ID,
          title: "Subagent Worker",
          adapter_id: "codex",
          execution_origin: "subagent",
          project_path: "/repo",
          updated_at: now,
        } as ConversationSessionListItem,
        turn_id: childTurn1.turn.id,
        turn_index: 1,
        part_id: `turn-${CHILD_SESSION_ID}-1-answer`,
        block_id: `turn-${CHILD_SESSION_ID}-1-answer`,
        card_type: "codex.answer",
        prompt_title: "Child prompt 1",
        snippet: "Child needle answer 1",
        score: 1,
        matched_fields: ["content"],
      } as unknown as ConversationSearchHit,
    ];
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (id: string) => {
        if (id === CHILD_SESSION_ID) return childDetail;
        return makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, [
          makeTurn(MAIN_SESSION_ID, 0, { prompt: "Main turn 0" }),
          makeTurn(MAIN_SESSION_ID, 1, { prompt: "Empty turn 1", empty: true }),
        ]);
      });

    renderApp();

    await waitFor(() =>
      expect(listConversationSessionsMock).toHaveBeenCalled(),
    );

    // 打开全局搜索并选择子代理命中
    fireEvent.keyDown(window, { key: "k", metaKey: true });
    const searchbox = await screen.findByRole("searchbox");
    fireEvent.keyDown(searchbox, { key: "Enter" });

    const targetCard = await waitFor(() => {
      const el = document.querySelector(
        `[data-conversation-card-id="turn-${CHILD_SESSION_ID}-1-answer"]`,
      );
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    expect(targetCard.className).toContain("ring-2");

    // 跳转到空内容轮次：不得被 preferredConversationTurnId 回弹到 turn 0
    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 1 },
        block: { kind: "prompt" },
      });
    });
    expect((await screen.findAllByText("Empty turn 1")).length).toBeGreaterThan(
      0,
    );
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${MAIN_SESSION_ID}-1`);
  });

  it("cancels stale slow jumps when a newer jump finishes first, and renders/keeps cards past index 12 after highlight fades", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";

    let resolveSlow!: (value: ConversationSessionDetail) => void;
    const slowPromise = new Promise<ConversationSessionDetail>((resolve) => {
      resolveSlow = resolve;
    });
    const slowDetail = makeDetail("slow-session", "slow0001", [
      makeTurn("slow-session", 0, { prompt: "Stale slow prompt" }),
    ]);
    const fastDetail = makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, [
      makeTurn(MAIN_SESSION_ID, 0, {
        extraCardCount: 16,
        answerText: "Final answer past limit 12",
      }),
    ]);

    getConversationSessionMock.mockReset().mockImplementation((id: string) => {
      if (id === "slow-session") return slowPromise;
      return Promise.resolve(fastDetail);
    });

    renderApp();

    // 连续触发两次跳转：slow 后发 fast
    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: "slow-session",
        turn: { kind: "turn-index", turnIndex: 0 },
        block: { kind: "prompt" },
      });
    });
    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 0 },
        block: {
          kind: "block-id",
          blockId: `turn-${MAIN_SESSION_ID}-0-answer`,
          cardType: "codex.answer",
        },
      });
    });

    const targetCard = await waitFor(() => {
      const el = document.querySelector(
        `[data-conversation-card-id="turn-${MAIN_SESSION_ID}-0-answer"]`,
      );
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    expect(targetCard.className).toContain("ring-2");

    // 慢请求此刻才返回，必须被 txId 拦截，不覆盖当前页面
    await act(async () => {
      resolveSlow(slowDetail);
      await Promise.resolve();
    });
    expect(screen.queryByText("Stale slow prompt")).toBeNull();
    expect(screen.getByText("Final answer past limit 12")).toBeTruthy();

    // 3.5 秒后高亮淡出，但已展开的第 17 张卡片依然保持挂载不回缩
    await act(async () => {
      vi.advanceTimersByTime(TURN_JUMP_HIGHLIGHT_DURATION_MS + 50);
    });
    expect(useTurnJumpStore.getState().highlight).toBeNull();
    expect(
      document.querySelector(
        `[data-conversation-card-id="turn-${MAIN_SESSION_ID}-0-answer"]`,
      ),
    ).toBeTruthy();
  });

  it("jumps from an aiwc:// session link inside Markdown to the exact 1-based turn (#8 -> turn_index 7)", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";

    const detail = makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, [
      makeTurn(MAIN_SESSION_ID, 0, {
        answerText: `See [earlier turn](aiwc://session/${OFF_PAGE_SHORT_ID}/turn/8)`,
        answerRenderer: "markdown",
      }),
    ]);
    const targetDetail = makeDetail(
      OFF_PAGE_SESSION_ID,
      OFF_PAGE_SHORT_ID,
      Array.from({ length: 10 }, (_, idx) =>
        makeTurn(OFF_PAGE_SESSION_ID, idx, {
          prompt: `Markdown link target T${idx + 1}`,
          answerText: `Markdown link answer T${idx + 1}`,
        }),
      ),
    );
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (id: string) =>
        id === OFF_PAGE_SHORT_ID || id === OFF_PAGE_SESSION_ID
          ? targetDetail
          : detail,
      );

    renderApp();

    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 0 },
        block: { kind: "prompt" },
      });
    });

    const link = await screen.findByRole(
      "link",
      { name: "earlier turn" },
      { timeout: 2000 },
    );
    fireEvent.click(link);

    expect(
      await screen.findByText("Markdown link target T8", {}, { timeout: 2000 }),
    ).toBeTruthy();
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${OFF_PAGE_SESSION_ID}-7`);
  });

  it("clears conflicting sidebar system filter, model tag filter, and hidden card visibility (Q1=B)", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";

    const sysTurn = makeTurn(MAIN_SESSION_ID, 0, {
      prompt: "System instructions turn 0",
      promptKind: "system",
      model: "model-alpha",
    });
    const betaTurn = makeTurn(MAIN_SESSION_ID, 1, {
      prompt: "Beta model prompt turn 1",
      model: "model-beta",
      answerText: "Hidden codex answer text",
    });
    const detail: ConversationSessionDetail = {
      ...makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, [sysTurn, betaTurn]),
      resolved_model_tags: {
        "model-alpha": [
          { id: "tag-alpha", name: "Alpha", colorTone: "primary" },
        ],
        "model-beta": [{ id: "tag-beta", name: "Beta", colorTone: "create" }],
      },
    };
    getConversationSessionMock.mockReset().mockResolvedValue(detail);
    useConversationUiStore.getState().updateSlice("session", (s) => ({
      ...s,
      contentVisibility: { ...s.contentVisibility, answer: false },
    }));

    renderApp();

    // 先打开会话并启用隐藏系统轮次
    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 1 },
        block: { kind: "prompt" },
      });
    });
    await screen.findByText("Beta model prompt turn 1");

    const hideSysTab = screen.queryByRole("button", { name: "隐藏系统" });
    if (hideSysTab) fireEvent.click(hideSysTab);

    // 跳转到系统轮次：自动关闭隐藏系统并停留在 turn 0
    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 0 },
        block: { kind: "prompt" },
      });
    });
    expect(
      await screen.findByText(
        "System instructions turn 0",
        {},
        { timeout: 2000 },
      ),
    ).toBeTruthy();
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${MAIN_SESSION_ID}-0`);

    // 切到 Alpha 标签筛选后跳向 Beta 的 Answer 卡片：自动清筛选并打开卡片可见性
    const alphaBtn = screen.queryByRole("button", { name: /Alpha/ });
    if (alphaBtn) fireEvent.click(alphaBtn);

    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 1 },
        block: {
          kind: "block-id",
          blockId: `turn-${MAIN_SESSION_ID}-1-answer`,
          cardType: "codex.answer",
        },
      });
    });
    const matches = await screen.findAllByText(
      "Hidden codex answer text",
      {},
      { timeout: 2000 },
    );
    expect(matches.length).toBeGreaterThan(0);
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${MAIN_SESSION_ID}-1`);
  });

  it("drills into subagent from memory-opened parent, returns to dispatching turn, and preserves memory return origin", async () => {
    navigationModelRef.current.activeHeaderTabId = "memory";
    navigationModelRef.current.activeSubNavId = "recent";

    const parentTurn0 = makeTurn(MAIN_SESSION_ID, 0, {
      prompt: "Dispatch subagent turn 0",
      answerText: "Dispatched worker",
    });
    parentTurn0.parts.push({
      id: "portal-part-1",
      turn_id: parentTurn0.turn.id,
      part_index: 5,
      role: "assistant",
      kind: "subagent",
      text: "",
      metadata_json: JSON.stringify({
        type: "subagent",
        child_session_id: CHILD_SESSION_ID,
        agent_role: "Explore",
        title: "Inspect codebase",
      }),
    });
    const parentTurn1 = makeTurn(MAIN_SESSION_ID, 1, {
      prompt: "Parent follow-up turn 1",
    });
    const parentDetail = makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, [
      parentTurn0,
      parentTurn1,
    ]);
    const childDetail = makeDetail(
      CHILD_SESSION_ID,
      "ccccdddd",
      [makeTurn(CHILD_SESSION_ID, 0, { prompt: "Subagent work" })],
      { executionOrigin: "subagent", title: "Worker" },
    );

    getRecentMemorySnapshotMock.mockResolvedValue({
      status: "ready",
      latestAttemptTaskId: null,
      latestAttemptError: null,
      snapshot: {
        windowHours: 48,
        contentGeneratedAt: now,
        publishedAt: now,
        projects: [
          {
            projectKey: "assetiweave",
            projectTitle: "AssetIWeave",
            projectPath: "/repo",
            summary: "",
            noMaterialChange: false,
            latestActivityAt: now,
            sourceSessionCount: 1,
            items: [],
            topics: [
              {
                topicId: "topic-1",
                topic: "Subagent Return",
                updatedAt: now,
                nodes: [
                  {
                    id: `${MAIN_SHORT_ID}#T0`,
                    parentId: null,
                    parentSummary: null,
                    status: "unexplored",
                    label: "未探索分支",
                    summary: "Parent node",
                    recordedAt: now,
                    sourceSessionId: MAIN_SESSION_ID,
                    turnIndex: 0,
                    sessionTitle: "Parent session",
                    sourceAgent: "codex",
                    sessionAvailable: true,
                  },
                ],
              },
            ],
          },
        ],
      },
    });
    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (id: string) =>
        id === CHILD_SESSION_ID ? childDetail : parentDetail,
      );

    renderApp();

    fireEvent.click(await screen.findByRole("button", { name: /跳回 T0/ }));
    expect(await screen.findByText("Dispatch subagent turn 0")).toBeTruthy();

    fireEvent.click(
      (await screen.findAllByRole("button", { name: /查看子会话/ }))[0]!,
    );
    expect(await screen.findByText("Subagent work")).toBeTruthy();

    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`返回父会话.*${MAIN_SHORT_ID}`),
      }),
    );
    expect(await screen.findByText("Dispatch subagent turn 0")).toBeTruthy();

    // 底层 memory 来源栈仍保留
    fireEvent.click(
      await screen.findByRole("button", { name: /返回.*近期记忆/ }),
    );
    expect(await screen.findByRole("button", { name: /跳回 T0/ })).toBeTruthy();
  });

  it("focuses the right preview scroll container with preventScroll on long session jump", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";

    const turns = Array.from({ length: 16 }, (_, i) =>
      makeTurn(MAIN_SESSION_ID, i, {
        prompt: `Long session prompt #${i}`,
        answerText: `Long session answer #${i}`,
      }),
    );
    getConversationSessionMock
      .mockReset()
      .mockResolvedValue(makeDetail(MAIN_SESSION_ID, MAIN_SHORT_ID, turns));

    const focusSpy = vi.spyOn(HTMLElement.prototype, "focus");
    renderApp();

    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-index", turnIndex: 14 },
        block: { kind: "prompt" },
      });
    });

    expect(await screen.findByText("Long session prompt #14")).toBeTruthy();
    await waitFor(() => {
      expect(Element.prototype.scrollIntoView).toHaveBeenCalled();
      expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
    });
  });

  it("returns from subagent to 0-based parentTurnIndex 7 (#8) cleanly", async () => {
    navigationModelRef.current.activeHeaderTabId = "conversations";
    navigationModelRef.current.activeSubNavId = "sessions";

    const parentTurns = Array.from({ length: 10 }, (_, idx) =>
      makeTurn(MAIN_SESSION_ID, idx, {
        prompt: `Parent prompt #${idx + 1}`,
        answerText: `Parent answer #${idx + 1}`,
      }),
    );
    parentTurns[7]!.parts.push({
      id: "portal-part-7",
      turn_id: parentTurns[7]!.turn.id,
      part_index: 5,
      role: "assistant",
      kind: "subagent",
      text: "",
      metadata_json: JSON.stringify({
        type: "subagent",
        child_session_id: CHILD_SESSION_ID,
        agent_role: "Explore",
        title: "Inspect turn 8",
      }),
    });
    const parentDetail = makeDetail(
      MAIN_SESSION_ID,
      MAIN_SHORT_ID,
      parentTurns,
    );
    const childDetail = makeDetail(
      CHILD_SESSION_ID,
      "ccccdddd",
      [makeTurn(CHILD_SESSION_ID, 0, { prompt: "Subagent for turn 8" })],
      { executionOrigin: "subagent", title: "Worker 8" },
    );

    getConversationSessionMock
      .mockReset()
      .mockImplementation(async (id: string) =>
        id === CHILD_SESSION_ID ? childDetail : parentDetail,
      );

    renderApp();

    await act(async () => {
      useTurnJumpStore.getState().requestJump({
        recordKind: "session",
        sessionId: MAIN_SESSION_ID,
        turn: { kind: "turn-number", turnNumber: 8 },
        block: { kind: "prompt" },
      });
    });
    expect(await screen.findByText("Parent prompt #8")).toBeTruthy();

    fireEvent.click(
      (await screen.findAllByRole("button", { name: /查看子会话/ }))[0]!,
    );
    expect(await screen.findByText("Subagent for turn 8")).toBeTruthy();

    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`返回父会话.*${MAIN_SHORT_ID}`),
      }),
    );
    expect(await screen.findByText("Parent prompt #8")).toBeTruthy();
    expect(
      useConversationUiStore.getState().slices.session.selectedQuestionId,
    ).toBe(`turn-${MAIN_SESSION_ID}-7`);
  });
});
