// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider, type Translator } from "../../i18n/I18nProvider";
import { commonZh } from "../../i18n/resources/zh/common";
import { memoryZh } from "../../i18n/resources/zh/memory";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import type { MemoryRecallSession } from "../../types/memory";
import { NotificationBanner } from "../notifications/NotificationBanner";
import { TooltipProvider } from "../ui/tooltip";
import { MemoryRecallWorkspace } from "./MemoryRecallWorkspace";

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
  createMemoryRecallSession: (scope?: unknown) =>
    mockCreateMemoryRecallSession(scope),
  getMemoryRecallSession: (id: string) => mockGetMemoryRecallSession(id),
  searchMemoryRecall: (params: unknown) => mockSearchMemoryRecall(params),
  sendMemoryRecallTurn: (id: string, query: string) =>
    mockSendMemoryRecallTurn(id, query),
  cancelMemoryRecallTurn: (turnId: string) =>
    mockCancelMemoryRecallTurn(turnId),
}));

const t: Translator = (key, vars) => {
  const dict: Record<string, string> = { ...commonZh, ...memoryZh };
  let value = dict[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      value = value.split(`{{${k}}}`).join(String(v));
    }
  }
  return value;
};

function makeRecallSession(
  overrides?: Partial<MemoryRecallSession>,
): MemoryRecallSession {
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
    agentId: "claude",
    model: null,
    turnCount: 0,
    activeTurnId: null,
    lastError: null,
    createdAt: "2026-11-15T10:00:00Z",
    updatedAt: "2026-11-15T10:00:00Z",
    turns: [],
    ...overrides,
  };
}

describe("MemoryRecallWorkspace", () => {
  let testQueryClient: QueryClient;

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
    mockCreateMemoryRecallSession.mockResolvedValue(makeRecallSession());
    mockGetMemoryRecallSession.mockResolvedValue(makeRecallSession());
  });

  afterEach(() => {
    cleanup();
    testQueryClient.clear();
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    vi.unstubAllGlobals();
  });

  it("renders a two-column skeleton while initial session creation is pending", () => {
    mockCreateMemoryRecallSession.mockImplementationOnce(
      () => new Promise(() => {}),
    );
    const { container } = render(<MemoryRecallWorkspace t={t} />);
    expect(container.querySelector(".ui-skeleton")).toBeTruthy();
  });

  it("preserves initial no-session empty state without pushing a notification toast", async () => {
    mockCreateMemoryRecallSession.mockRejectedValueOnce(
      new Error("Desktop required"),
    );

    render(<MemoryRecallWorkspace t={t} />);

    expect(
      await screen.findByText("浏览器预览不提供 Recall 数据"),
    ).toBeTruthy();
    expect(screen.getByText("Desktop required")).toBeTruthy();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();
  });

  it("routes start-session, send-turn, cancel-turn, and open-reference failures to NotificationBanner without inline error box", async () => {
    const activeTurnSession = makeRecallSession({
      turnCount: 1,
      activeTurnId: "turn-running",
      turns: [
        {
          id: "turn-running",
          sessionId: "recall-session-1",
          sequence: 0,
          conversationSessionId: "conv-1",
          conversationTurnId: "conv-turn-1",
          status: "running",
          userText: "Why AppService?",
          structuredOutput: null,
          lastError: null,
          createdAt: "2026-11-15T10:00:00Z",
          updatedAt: "2026-11-15T10:00:00Z",
        },
      ],
    });
    const completedWithRefSession = makeRecallSession({
      turnCount: 1,
      activeTurnId: null,
      turns: [
        {
          id: "turn-ref",
          sessionId: "recall-session-1",
          sequence: 0,
          conversationSessionId: "conv-1",
          conversationTurnId: "conv-turn-1",
          status: "completed",
          userText: "Why AppService?",
          structuredOutput: {
            answer: "Single boundary in backend/asset_core",
            sessionReferences: [],
            contentReferences: [
              {
                recordKind: "session",
                sessionId: "conv-1",
                turnId: "conv-turn-1",
                partId: null,
                blockId: "block-1",
              },
            ],
            followUpSuggestions: [],
          },
          lastError: null,
          createdAt: "2026-11-15T10:00:00Z",
          updatedAt: "2026-11-15T10:01:00Z",
        },
      ],
    });

    mockCreateMemoryRecallSession
      .mockResolvedValueOnce(completedWithRefSession)
      .mockRejectedValueOnce(new Error("start session failed"));
    mockSendMemoryRecallTurn.mockRejectedValueOnce(
      new Error("send turn failed"),
    );
    mockCancelMemoryRecallTurn.mockRejectedValueOnce(
      new Error("cancel turn failed"),
    );
    mockSearchMemoryRecall
      .mockResolvedValueOnce({ hits: [], total: 0 })
      .mockRejectedValueOnce(new Error("reference search failed"));

    const onNavigate = vi.fn();
    const view = render(
      <MemoryRecallWorkspace onNavigate={onNavigate} t={t} />,
    );
    await screen.findByText("Single boundary in backend/asset_core");

    // 1. Start new session failure -> NotificationBanner
    fireEvent.click(screen.getByRole("button", { name: "新建会话" }));
    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(
      await within(notificationRegion).findByText("start session failed"),
    ).toBeTruthy();
    expect(screen.getAllByText("start session failed")).toHaveLength(1);

    // 2. Send turn failure -> NotificationBanner
    fireEvent.change(screen.getByLabelText("回忆问题"), {
      target: { value: "Follow-up question" },
    });
    fireEvent.click(screen.getByRole("button", { name: "发送" }));
    expect(
      await within(notificationRegion).findByText("send turn failed"),
    ).toBeTruthy();
    expect(screen.getAllByText("send turn failed")).toHaveLength(1);

    // 3. Open reference missing hit -> NotificationBanner
    fireEvent.click(screen.getByRole("button", { name: "打开来源 1" }));
    expect(
      await within(notificationRegion).findByText("来源暂时不可用"),
    ).toBeTruthy();
    expect(screen.getAllByText("来源暂时不可用")).toHaveLength(1);

    // 4. Open reference search error -> NotificationBanner
    fireEvent.click(screen.getByRole("button", { name: "打开来源 1" }));
    expect(
      await within(notificationRegion).findByText("reference search failed"),
    ).toBeTruthy();
    expect(screen.getAllByText("reference search failed")).toHaveLength(1);

    // 5. Cancel running turn failure -> NotificationBanner
    view.unmount();
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    testQueryClient.clear();
    mockCreateMemoryRecallSession.mockResolvedValueOnce(activeTurnSession);
    render(<MemoryRecallWorkspace onNavigate={onNavigate} t={t} />);
    await screen.findByRole("button", { name: "取消" });

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    const cancelRegion = await screen.findByRole("region", {
      name: "通知消息",
    });
    expect(
      await within(cancelRegion).findByText("cancel turn failed"),
    ).toBeTruthy();
    expect(screen.getAllByText("cancel turn failed")).toHaveLength(1);
    await waitFor(() => {
      expect(mockCancelMemoryRecallTurn).toHaveBeenCalledWith("turn-running");
    });
  });

  it("keeps persisted turn lastError inline inside the turn card", async () => {
    mockCreateMemoryRecallSession.mockResolvedValueOnce(
      makeRecallSession({
        turnCount: 1,
        turns: [
          {
            id: "turn-failed",
            sessionId: "recall-session-1",
            sequence: 0,
            conversationSessionId: "conv-1",
            conversationTurnId: "conv-turn-1",
            status: "failed",
            userText: "Failed question",
            structuredOutput: null,
            lastError: "Agent timed out",
            createdAt: "2026-11-15T10:00:00Z",
            updatedAt: "2026-11-15T10:01:00Z",
          },
        ],
      }),
    );

    render(<MemoryRecallWorkspace t={t} />);

    const turnArticle = (await screen.findByText("Failed question")).closest(
      "article",
    );
    expect(turnArticle).toBeTruthy();
    expect(
      within(turnArticle as HTMLElement).getByText("Agent timed out"),
    ).toBeTruthy();
  });
});
