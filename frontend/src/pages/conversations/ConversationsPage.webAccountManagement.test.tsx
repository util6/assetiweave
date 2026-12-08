/* @vitest-environment jsdom */
import type { ConversationSessionDetail } from "../../types";

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { NotificationBanner } from "../../components/notifications/NotificationBanner";
import { TaskCenterProvider } from "../../app/backgroundTasks/TaskCenterProvider";
import { I18nProvider } from "../../i18n/I18nProvider";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { AccountStatus, AccountView } from "../../types/accounts";
import type { TaskView } from "../../types/taskCenter";
import type {
  ConversationAdapter,
  ConversationSessionListItem,
} from "../../types";
import { ConversationsPage } from "./ConversationsPage";

const listAccountsMock = vi.hoisted(() => vi.fn());
const startWebAccountsSyncTaskMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const listWebRecordSessionsMock = vi.hoisted(() => vi.fn());
const getWebRecordSessionMock = vi.hoisted(() => vi.fn());
const startSyncMock = vi.hoisted(() => vi.fn());
const listPublicTasksMock = vi.hoisted(() => vi.fn());
const cancelPublicTaskMock = vi.hoisted(() => vi.fn());
const taskUpdatedListenerRef = vi.hoisted(() => ({
  callback: null as null | ((task: TaskView) => void),
}));

vi.mock("../../services/accounts", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/accounts")
  >("../../services/accounts");
  return {
    ...actual,
    listAccounts: listAccountsMock,
    startWebAccountsSyncTask: startWebAccountsSyncTaskMock,
  };
});

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    getWebRecordSession: getWebRecordSessionMock,
    listConversationAdapters: listConversationAdaptersMock,
    listConversationSessions: listConversationSessionsMock,
    listWebRecordSessions: listWebRecordSessionsMock,
  };
});

vi.mock("../../services/taskCenterService", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/taskCenterService")
  >("../../services/taskCenterService");
  return {
    ...actual,
    cancelPublicTask: cancelPublicTaskMock,
    listPublicTasks: listPublicTasksMock,
    subscribeTaskUpdated: (callback: (task: TaskView) => void) => {
      taskUpdatedListenerRef.callback = callback;
      return Promise.resolve(() => {
        if (taskUpdatedListenerRef.callback === callback) {
          taskUpdatedListenerRef.callback = null;
        }
      });
    },
  };
});

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({
    startSync: startSyncMock,
    taskFor: () => null,
  }),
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

const webAdapters: ConversationAdapter[] = [
  {
    id: "chatgpt-web",
    name: "ChatGPT Web",
    kind: "external",
    version: "2.0.0",
    enabled: true,
    trust_state: "built_in",
    capabilities: ["web_records"],
    input_kinds: ["live"],
    created_at: "2026-11-25T00:00:00Z",
    updated_at: "2026-11-25T00:00:00Z",
  },
  {
    id: "gemini-web",
    name: "Gemini Web",
    kind: "external",
    version: "2.0.0",
    enabled: true,
    trust_state: "built_in",
    capabilities: ["web_records"],
    input_kinds: ["live"],
    created_at: "2026-11-25T00:00:00Z",
    updated_at: "2026-11-25T00:00:00Z",
  },
];

function buildWebAccount(
  overrides: {
    id: string;
    status: AccountStatus;
    siteId: string;
    sourceId: string;
    displayName: string;
    identifier: string;
    engine?: "chrome" | "edge";
  },
): AccountView {
  return {
    account: {
      id: overrides.id,
      domain: "web",
      provider: "example",
      auth_type: "browser_profile",
      display_name: overrides.displayName,
      account_identifier: overrides.identifier,
      avatar_url: null,
      status: overrides.status,
      last_verified_at: "2026-11-25T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: overrides.id,
      site_id: overrides.siteId,
      browser_engine: overrides.engine ?? "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: `~/.assetiweave/web-profiles/${overrides.id}`,
      source_id: overrides.sourceId,
      keep_alive_enabled: false,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T10:00:00Z",
    },
  };
}

const geminiAccount = (status: AccountStatus) =>
  buildWebAccount({
    id: "acc-gemini",
    status,
    siteId: "gemini-web",
    sourceId: "src-gemini-1",
    displayName: "Gemini Personal",
    identifier: "personal@gmail.com",
    engine: "edge",
  });

const chatgptAccount = (status: AccountStatus = "active") =>
  buildWebAccount({
    id: "acc-chatgpt",
    status,
    siteId: "chatgpt-web",
    sourceId: "src-chatgpt-1",
    displayName: "ChatGPT Work",
    identifier: "work@openai.com",
  });

let accountsFixture: AccountView[] = [];

const webSessionsFixture: ConversationSessionListItem[] = [
  {
    id: "sess-gemini",
    source_id: "src-gemini-1",
    adapter_id: "gemini-web",
    external_id: "ext-2",
    title: "Gemini Session",
    project_path: null,
    started_at: "2026-11-25T08:00:00Z",
    updated_at: "2026-11-25T08:30:00Z",
    missing: false,
    created_at: "2026-11-25T08:00:00Z",
    imported_at: "2026-11-25T08:30:00Z",
    turn_count: 1,
  },
];

const webSessionDetailFixture: ConversationSessionDetail = {
  session: webSessionsFixture[0]!,
  turns: [
    {
      turn: {
        id: "turn-1",
        imported_at: "2026-11-25T09:00:00Z",
        session_id: "sess-gemini",
        started_at: "2026-11-25T09:00:00Z",
        title: "First turn",
        turn_index: 0,
        prompt: "First prompt",
      },
      parts: [],
      projected_content_nodes: [],
    },
  ],
};

let queryClient: QueryClient;

function renderPage() {
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider>
        <TaskCenterProvider>
          <NotificationBanner />
          <ConversationsPage
            appShortcuts={[]}
            onManualOpen={vi.fn()}
            onNotify={vi.fn()}
            onNotifyError={vi.fn()}
            onOpenSettings={vi.fn()}
            recordKind="web"
          />
        </TaskCenterProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function openAccountMenu() {
  const trigger = screen.getByRole("button", { name: "网页账号切换栏" });
  // jsdom 中所有元素 rect 均为 (0,0,0,0)；传入非零坐标避免与 ResizableColumns 分隔条在 (0,0) 的捕获期碰撞。
  fireEvent.pointerDown(trigger, {
    button: 0,
    ctrlKey: false,
    clientX: 200,
    clientY: 200,
  });
}

function makeTask(overrides: Partial<TaskView>): TaskView {
  return {
    id: "task-x",
    kind: "WebAccountSync",
    category: "account/web_sync",
    title: "Sync web accounts",
    tenant_id: "default",
    state: "running",
    outcome: null,
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 2,
    change_class: "structural",
    ...overrides,
  };
}

function createMockLocalStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: () => values.clear(),
    getItem: (key: string) => values.get(key) ?? null,
    key: (index: number) => Array.from(values.keys())[index] ?? null,
    removeItem: (key: string) => {
      values.delete(key);
    },
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
  };
}

describe("ConversationsPage web account management wiring", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
    queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false, gcTime: 0, staleTime: 0 },
      },
    });
    taskUpdatedListenerRef.callback = null;
    window.scrollTo = vi.fn();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    accountsFixture = [chatgptAccount(), geminiAccount("active")];
    listPublicTasksMock.mockReset().mockResolvedValue([]);
    listAccountsMock
      .mockReset()
      .mockImplementation(async () => accountsFixture);
    startWebAccountsSyncTaskMock.mockReset().mockResolvedValue(
      makeTask({ id: "sync-task-1" }),
    );
    listConversationAdaptersMock.mockReset().mockResolvedValue(webAdapters);
    listConversationSessionsMock.mockReset().mockResolvedValue([]);
    getWebRecordSessionMock
      .mockReset()
      .mockResolvedValue(webSessionDetailFixture);
    listWebRecordSessionsMock
      .mockReset()
      .mockResolvedValue(webSessionsFixture);
    startSyncMock.mockReset().mockResolvedValue({
      id: "sync-web-1",
      status: "running",
      record_kind: "web",
    });
    cancelPublicTaskMock
      .mockReset()
      .mockImplementation(async (taskId: string) =>
        makeTask({ id: taskId, state: "canceled" }),
      );
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    cleanup();
    vi.unstubAllGlobals();
  });

  it("opens the account manager dialog grouped by site and closes it", async () => {
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    fireEvent.click(screen.getByRole("button", { name: "管理账号" }));

    expect(await screen.findByText("网页账号管理")).toBeDefined();
    expect(screen.getByText("ChatGPT")).toBeDefined();
    expect(screen.getByText("Gemini")).toBeDefined();

    const chatgptSection = document.querySelector(
      '[data-site-id="chatgpt-web"]',
    ) as HTMLElement;
    const geminiSection = document.querySelector(
      '[data-site-id="gemini-web"]',
    ) as HTMLElement;
    expect(within(chatgptSection).getByText("work@openai.com")).toBeDefined();
    expect(
      within(geminiSection).getByText("personal@gmail.com"),
    ).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "关闭账号管理" }));
    await waitFor(() => expect(screen.queryByText("网页账号管理")).toBeNull());
  });

  it("emits a deduplicated top-right warning with Verify now action for a single reauth account", async () => {
    accountsFixture = [chatgptAccount(), geminiAccount("needs_reauth")];
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    expect(screen.queryByTestId("web-account-reauth-banner")).toBeNull();
    expect(screen.queryByTestId("web-account-switcher-bar")).toBeNull();

    const alert = await screen.findByRole("alert");
    expect(alert.getAttribute("data-tone")).toBe("warning");
    expect(alert.textContent).toContain("personal@gmail.com");

    // Refetching identical accounts should not duplicate the warning
    await act(async () => {
      await queryClient.invalidateQueries();
    });
    await waitFor(() => expect(listAccountsMock).toHaveBeenCalledTimes(2));
    expect(screen.getAllByRole("alert")).toHaveLength(1);

    fireEvent.click(within(alert).getByRole("button", { name: "立即验证" }));

    await waitFor(() =>
      expect(startWebAccountsSyncTaskMock).toHaveBeenCalledWith({
        account_ids: ["acc-gemini"],
        allow_interactive: true,
      }),
    );
  });

  it("resumes verification from the toolbar dropdown Verify now button", async () => {
    accountsFixture = [chatgptAccount(), geminiAccount("needs_reauth")];
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    await screen.findByTestId("web-account-reauth-count");
    openAccountMenu();

    fireEvent.click(
      await screen.findByRole("button", {
        name: "立即验证账号 personal@gmail.com",
      }),
    );

    await waitFor(() =>
      expect(startWebAccountsSyncTaskMock).toHaveBeenCalledWith({
        account_ids: ["acc-gemini"],
        allow_interactive: true,
      }),
    );
  });

  it("emits a Manage Accounts action when multiple accounts need reauth", async () => {
    accountsFixture = [
      chatgptAccount("needs_reauth"),
      geminiAccount("needs_reauth"),
    ];
    renderPage();

    const alert = await screen.findByRole("alert");
    expect(alert.getAttribute("data-tone")).toBe("warning");
    expect(alert.textContent).toContain("work@openai.com");
    expect(alert.textContent).toContain("personal@gmail.com");

    fireEvent.click(within(alert).getByRole("button", { name: "管理账号" }));
    expect(await screen.findByText("网页账号管理")).toBeDefined();
  });

  it("does not emit a reauth warning or render banner when no account needs reauth", async () => {
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    expect(screen.queryByTestId("web-account-reauth-banner")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows a takeover notice while a web account task waits for interaction and cancels it", async () => {
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    await waitFor(() => expect(taskUpdatedListenerRef.callback).not.toBeNull());

    await act(async () => {
      taskUpdatedListenerRef.callback?.(
        makeTask({
          id: "task-x",
          category: "account/web_sync",
          stages: [
            {
              id: "waiting_interactive",
              name: "Waiting for interaction",
              status: "running",
              metrics: [],
              failures: [],
              metadata: {
                account_id: "acc-gemini",
                site_id: "gemini-web",
              },
            },
          ],
        }),
      );
    });

    expect(await screen.findByText("等待你在浏览器窗口中确认")).toBeDefined();
    expect(
      screen.getByText("personal@gmail.com", { selector: "p" }),
    ).toBeDefined();
    expect(screen.getByText(/已在 Edge 中打开登录窗口/)).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "取消" }));

    await waitFor(() =>
      expect(cancelPublicTaskMock).toHaveBeenCalledWith("task-x"),
    );
  });

  it("refreshes accounts after a web account task reaches a terminal state", async () => {
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    await waitFor(() => expect(listAccountsMock).toHaveBeenCalledTimes(1));

    await act(async () => {
      taskUpdatedListenerRef.callback?.(
        makeTask({
          id: "terminal-task",
          state: "succeeded",
          outcome: "success",
          revision: 3,
          capabilities: {
            cancellable: false,
            retryable: false,
            clearable: true,
          },
        }),
      );
    });

    await waitFor(() =>
      expect(listAccountsMock.mock.calls.length).toBeGreaterThanOrEqual(2),
    );
  });
});
