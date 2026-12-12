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
const getLocalWebBridgeStatusMock = vi.hoisted(() => vi.fn());
const listWebCompanionInstancesMock = vi.hoisted(() => vi.fn());
const startWebCompanionSyncTaskMock = vi.hoisted(() => vi.fn());
const listConversationAdaptersMock = vi.hoisted(() => vi.fn());
const listConversationSessionsMock = vi.hoisted(() => vi.fn());
const listWebRecordSessionsMock = vi.hoisted(() => vi.fn());
const getWebRecordSessionMock = vi.hoisted(() => vi.fn());
const startSyncMock = vi.hoisted(() => vi.fn());
const listPublicTasksMock = vi.hoisted(() => vi.fn());
const taskUpdatedListenerRef = vi.hoisted(() => ({
  callback: null as null | ((task: TaskView) => void),
}));

vi.mock("../../services/accounts", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/accounts")
  >("../../services/accounts");
  return {
    ...actual,
    getLocalWebBridgeStatus: getLocalWebBridgeStatusMock,
    listAccounts: listAccountsMock,
    listWebCompanionInstances: listWebCompanionInstancesMock,
    startWebCompanionSyncTask: startWebCompanionSyncTaskMock,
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

function buildWebAccount(overrides: {
  id: string;
  status: AccountStatus;
  siteId: string;
  sourceId: string;
  displayName: string;
  identifier: string;
}): AccountView {
  return {
    account: {
      id: overrides.id,
      domain: "web",
      provider: "google",
      auth_type: "companion_bridge",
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
      source_id: overrides.sourceId,
      last_synced_at: "2026-11-25T10:00:00Z",
    },
  };
}

const geminiAccount = (status: AccountStatus = "active") =>
  buildWebAccount({
    id: "acc-gemini",
    status,
    siteId: "gemini-web",
    sourceId: "src-gemini-1",
    displayName: "Gemini Personal",
    identifier: "personal@gmail.com",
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
            onOpenSettings={vi.fn()}
            recordKind="web"
          />
        </TaskCenterProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function makeTask(overrides: Partial<TaskView>): TaskView {
  return {
    id: "task-x",
    kind: "WebCompanionSync",
    category: "account/web_companion_sync",
    title: "同步网页伴侣账号",
    tenant_id: "default",
    state: "running",
    outcome: null,
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: false, retryable: false, clearable: true },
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
    accountsFixture = [chatgptAccount(), geminiAccount()];
    listPublicTasksMock.mockReset().mockResolvedValue([]);
    listAccountsMock
      .mockReset()
      .mockImplementation(async () => accountsFixture);
    getLocalWebBridgeStatusMock.mockReset().mockResolvedValue({
      server_id: "srv-1",
      running: true,
      port: 47329,
      diagnostic: null,
      extension_dir: "/repo/extensions/web-companion/dist",
      paired_instance_count: 0,
      online_instance_count: 0,
      pairing_code_pending: false,
    });
    listWebCompanionInstancesMock.mockReset().mockResolvedValue([]);
    startWebCompanionSyncTaskMock
      .mockReset()
      .mockResolvedValue(makeTask({ id: "sync-task-1" }));
    listConversationAdaptersMock.mockReset().mockResolvedValue(webAdapters);
    listConversationSessionsMock.mockReset().mockResolvedValue([]);
    getWebRecordSessionMock
      .mockReset()
      .mockResolvedValue(webSessionDetailFixture);
    listWebRecordSessionsMock.mockReset().mockResolvedValue(webSessionsFixture);
    startSyncMock.mockReset().mockResolvedValue({
      id: "sync-web-1",
      status: "running",
      record_kind: "web",
    });
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    resetWorkspaceUiStores();
    cleanup();
    vi.unstubAllGlobals();
  });

  it("opens the companion & account manager dialog grouped by site and closes it", async () => {
    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    fireEvent.click(screen.getByRole("button", { name: "管理账号" }));

    expect(await screen.findByText("网页账号管理")).toBeDefined();
    expect(
      await screen.findByTestId("web-companion-bridge-section"),
    ).toBeDefined();
    expect(screen.getByText("ChatGPT")).toBeDefined();
    expect(screen.getByText("Gemini")).toBeDefined();

    const chatgptSection = document.querySelector(
      '[data-site-id="chatgpt-web"]',
    ) as HTMLElement;
    const geminiSection = document.querySelector(
      '[data-site-id="gemini-web"]',
    ) as HTMLElement;
    expect(within(chatgptSection).getByText("work@openai.com")).toBeDefined();
    expect(within(geminiSection).getByText("personal@gmail.com")).toBeDefined();

    fireEvent.click(screen.getByRole("button", { name: "关闭账号管理" }));
    await waitFor(() => expect(screen.queryByText("网页账号管理")).toBeNull());
  });

  it("broadcasts a gentle info notice via NotificationBanner when no companion is online", async () => {
    startWebCompanionSyncTaskMock.mockResolvedValueOnce(
      makeTask({
        id: "sync-offline-1",
        state: "succeeded",
        outcome: "success",
        result: {
          outcome: "companion_offline",
          task_id: null,
          settlement_status: null,
          site_reports: [],
          site_ids: [],
        },
      }),
    );

    renderPage();

    await screen.findByTestId("web-account-toolbar-control");
    fireEvent.click(screen.getByRole("button", { name: "全部同步" }));

    const statusNotice = await screen.findByRole("status");
    expect(statusNotice.getAttribute("data-tone")).toBe("info");
    expect(statusNotice.textContent).toContain("当前无在线浏览器伴侣");
    expect(screen.queryByTestId("web-account-reauth-banner")).toBeNull();
  });

  it("refreshes accounts after a web companion task reaches a terminal state", async () => {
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
        }),
      );
    });

    await waitFor(() =>
      expect(listAccountsMock.mock.calls.length).toBeGreaterThanOrEqual(2),
    );
  });
});
