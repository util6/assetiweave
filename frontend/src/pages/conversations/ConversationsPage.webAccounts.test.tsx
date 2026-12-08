/* @vitest-environment jsdom */
import type { ConversationSessionDetail } from "../../types";

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { TaskCenterProvider } from "../../app/backgroundTasks/TaskCenterProvider";
import { I18nProvider } from "../../i18n/I18nProvider";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { AccountView } from "../../types/accounts";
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
const taskUpdatedListenerRef = vi.hoisted(() => ({
  callback: null as null | ((task: TaskView) => void),
}));
const conversationSyncTaskMock = vi.hoisted(() => ({
  current: null as null | Record<string, unknown>,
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
    taskFor: (recordKind: "session" | "web") =>
      conversationSyncTaskMock.current?.record_kind === recordKind
        ? conversationSyncTaskMock.current
        : null,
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

const webAccountsFixture: AccountView[] = [
  {
    account: {
      id: "acc-chatgpt",
      domain: "web",
      provider: "openai",
      auth_type: "browser_profile",
      display_name: "ChatGPT Work",
      account_identifier: "work@openai.com",
      avatar_url: null,
      status: "active",
      last_verified_at: "2026-11-25T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: "acc-chatgpt",
      site_id: "chatgpt-web",
      browser_engine: "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: "~/.assetiweave/web-profiles/acc-chatgpt",
      source_id: "src-chatgpt-1",
      keep_alive_enabled: false,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T10:00:00Z",
    },
  },
  {
    account: {
      id: "acc-gemini",
      domain: "web",
      provider: "google",
      auth_type: "browser_profile",
      display_name: "Gemini Personal",
      account_identifier: "personal@gmail.com",
      avatar_url: null,
      status: "needs_reauth",
      last_verified_at: "2026-11-25T08:00:00Z",
      expires_at: null,
      last_error_code: "challenge_required",
      last_error_message: "Needs verification",
      metadata_json: null,
      created_at: "2026-11-25T07:00:00Z",
      updated_at: "2026-11-25T08:00:00Z",
    },
    web_sync: {
      account_id: "acc-gemini",
      site_id: "gemini-web",
      browser_engine: "edge",
      browser_binary_stored_path: null,
      profile_stored_path: "~/.assetiweave/web-profiles/acc-gemini",
      source_id: "src-gemini-1",
      keep_alive_enabled: true,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T08:00:00Z",
    },
  },
];

const webSessionsFixture: ConversationSessionListItem[] = [
  {
    id: "sess-chatgpt",
    source_id: "src-chatgpt-1",
    adapter_id: "chatgpt-web",
    external_id: "ext-1",
    title: "ChatGPT Session",
    project_path: null,
    started_at: "2026-11-25T09:00:00Z",
    updated_at: "2026-11-25T10:00:00Z",
    missing: false,
    created_at: "2026-11-25T09:00:00Z",
    imported_at: "2026-11-25T10:00:00Z",
    turn_count: 1,
  },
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
        session_id: "sess-chatgpt",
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

function renderPage(recordKind: "session" | "web") {
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider>
        <TaskCenterProvider>
          <ConversationsPage
            appShortcuts={[]}
            onManualOpen={vi.fn()}
            onNotify={vi.fn()}
            onNotifyError={vi.fn()}
            onOpenSettings={vi.fn()}
            recordKind={recordKind}
          />
        </TaskCenterProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function openAccountMenu() {
  const trigger = screen.getByRole("button", { name: "Web account switcher" });
  // jsdom 中所有元素 rect 均为 (0,0,0,0)；传入非零坐标避免与 ResizableColumns 分隔条在 (0,0) 的捕获期碰撞。
  fireEvent.pointerDown(trigger, {
    button: 0,
    ctrlKey: false,
    clientX: 200,
    clientY: 200,
  });
}

describe("ConversationsPage web account toolbar integration", () => {
  beforeEach(() => {
    queryClient = new QueryClient({
      defaultOptions: {
        queries: {
          retry: false,
          gcTime: 0,
          staleTime: 0,
        },
      },
    });
    conversationSyncTaskMock.current = null;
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
    listPublicTasksMock.mockReset().mockResolvedValue([]);
    listAccountsMock.mockReset().mockResolvedValue(webAccountsFixture);
    startWebAccountsSyncTaskMock
      .mockReset()
      .mockResolvedValue({ id: "sync-web-task-1", state: "running" });
    listConversationAdaptersMock.mockReset().mockResolvedValue(webAdapters);
    listConversationSessionsMock.mockReset().mockResolvedValue([]);
    getWebRecordSessionMock
      .mockReset()
      .mockResolvedValue(webSessionDetailFixture);
    listWebRecordSessionsMock
      .mockReset()
      .mockImplementation(async (params: { source_id?: string | null }) =>
        params?.source_id
          ? webSessionsFixture.filter((s) => s.source_id === params.source_id)
          : webSessionsFixture,
      );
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

  it("does not render web account toolbar control or query accounts in local session mode", async () => {
    renderPage("session");

    await waitFor(() =>
      expect(listConversationSessionsMock).toHaveBeenCalledTimes(1),
    );
    expect(screen.queryByTestId("web-account-toolbar-control")).toBeNull();
    expect(screen.queryByTestId("web-account-switcher-bar")).toBeNull();
    expect(screen.queryByTestId("web-account-reauth-banner")).toBeNull();
    expect(listAccountsMock).not.toHaveBeenCalled();
  });

  it("embeds web account control inside the single toolbar with zero banners between toolbar and content", async () => {
    const { container } = renderPage("web");

    const control = await screen.findByTestId("web-account-toolbar-control");
    const toolbarRoot = container.querySelector("[data-toolbar-root]");
    expect(toolbarRoot?.contains(control)).toBe(true);
    expect(screen.queryByTestId("web-account-switcher-bar")).toBeNull();
    expect(screen.queryByTestId("web-account-reauth-banner")).toBeNull();

    const toolbarSlot = container.querySelector("[data-workspace-toolbar]");
    expect(toolbarSlot).not.toBeNull();
    const contentSibling = toolbarSlot?.nextElementSibling;
    expect(contentSibling).not.toBeNull();
    expect(
      contentSibling?.querySelector("[data-render-safe-scroll-surface]"),
    ).not.toBeNull();
  });

  it("filters web record sessions by source_id when selecting an account and restores all on All Accounts", async () => {
    renderPage("web");

    await screen.findByTestId("web-account-toolbar-control");
    expect(listAccountsMock).toHaveBeenCalledWith({
      domain: "web",
    });

    await screen.findByText("ChatGPT Session");
    await screen.findByText("All Accounts");
    expect(
      screen.getByTestId("web-account-toolbar-control").textContent,
    ).toContain("2");

    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /personal@gmail\.com/i }),
    );

    await waitFor(() =>
      expect(listWebRecordSessionsMock).toHaveBeenCalledWith(
        expect.objectContaining({ source_id: "src-gemini-1" }),
      ),
    );
    await screen.findByText("Gemini Session");
    expect(screen.queryByText("ChatGPT Session")).toBeNull();

    fireEvent.click(
      screen.getByRole("button", { name: /Sync account personal@gmail\.com/i }),
    );
    await waitFor(() =>
      expect(startWebAccountsSyncTaskMock).toHaveBeenCalledWith({
        account_ids: ["acc-gemini"],
        allow_interactive: true,
      }),
    );

    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /All Accounts/i }),
    );

    await waitFor(() => {
      expect(
        listWebRecordSessionsMock.mock.calls.some(
          (call) => (call[0] as { source_id?: string }).source_id === undefined,
        ),
      ).toBe(true);
    });
    expect(await screen.findByText("Gemini Session")).toBeTruthy();
  });

  it("disables conflicting sync actions during web sync while keeping record browsing and switcher enabled", async () => {
    conversationSyncTaskMock.current = {
      id: "sync-running-web",
      record_kind: "web",
      status: "running",
    };

    renderPage("web");

    await screen.findByTestId("web-account-toolbar-control");
    await screen.findByText("ChatGPT Session");

    const primarySyncBtn = screen.getByRole("button", {
      name: "Syncing...",
    }) as HTMLButtonElement;
    const quickSyncBtn = screen.getByRole("button", {
      name: "Sync All",
    }) as HTMLButtonElement;
    const switcherBtn = screen.getByRole("button", {
      name: "Web account switcher",
    }) as HTMLButtonElement;

    expect(primarySyncBtn.disabled).toBe(true);
    expect(quickSyncBtn.disabled).toBe(true);
    expect(switcherBtn.disabled).toBe(false);

    const sessionButton = screen.getByRole("button", {
      name: /Open session ChatGPT Session/i,
    }) as HTMLButtonElement;
    expect(sessionButton.disabled).toBe(false);
    fireEvent.click(sessionButton);

    await waitFor(() => expect(getWebRecordSessionMock).toHaveBeenCalled());
  });

  it("auto-refreshes web accounts and web record sessions on terminal task-updated events", async () => {
    renderPage("web");

    await screen.findByTestId("web-account-toolbar-control");
    await waitFor(() => expect(listAccountsMock).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(listWebRecordSessionsMock).toHaveBeenCalledTimes(1),
    );
    expect(taskUpdatedListenerRef.callback).not.toBeNull();

    await act(async () => {
      taskUpdatedListenerRef.callback?.({
        id: "web-sync-task-99",
        kind: "WebAccountSync",
        category: "accounts/sync",
        title: "Sync web accounts",
        tenant_id: "default",
        state: "succeeded",
        outcome: "success",
        stages: [],
        metrics: [],
        failures: [],
        capabilities: {
          cancellable: false,
          retryable: false,
          clearable: true,
        },
        revision: 2,
        change_class: "structural",
      });
    });

    await waitFor(() =>
      expect(listAccountsMock.mock.calls.length).toBeGreaterThanOrEqual(2),
    );
    await waitFor(() =>
      expect(
        listWebRecordSessionsMock.mock.calls.length,
      ).toBeGreaterThanOrEqual(2),
    );
  });
});
