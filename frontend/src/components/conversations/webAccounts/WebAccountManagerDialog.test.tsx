/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, useI18n } from "../../../i18n/I18nProvider";
import { useNotificationStore } from "../../../store/notifications/notificationStore";
import type {
  AccountStatus,
  AccountView,
  WebBridgeStatusView,
  WebCompanionInstanceView,
} from "../../../types/accounts";
import { WebAccountManagerDialog } from "./WebAccountManagerDialog";

vi.mock("../../../services/accounts", async () => {
  const actual = await vi.importActual<typeof import("../../../services/accounts")>(
    "../../../services/accounts",
  );
  return {
    ...actual,
    deleteAccount: vi.fn(),
    generateLocalWebBridgePairingCode: vi.fn(),
    getLocalWebBridgeStatus: vi.fn(),
    listWebCompanionInstances: vi.fn(),
    revokeWebCompanionInstance: vi.fn(),
    setAccountEnabled: vi.fn(),
    setLocalWebBridgePort: vi.fn(),
    startWebCompanionSyncTask: vi.fn(),
  };
});

import {
  deleteAccount,
  generateLocalWebBridgePairingCode,
  getLocalWebBridgeStatus,
  listWebCompanionInstances,
  revokeWebCompanionInstance,
  setAccountEnabled,
  setLocalWebBridgePort,
  startWebCompanionSyncTask,
} from "../../../services/accounts";

const statusMock = vi.mocked(getLocalWebBridgeStatus);
const setPortMock = vi.mocked(setLocalWebBridgePort);
const generateCodeMock = vi.mocked(generateLocalWebBridgePairingCode);
const listInstancesMock = vi.mocked(listWebCompanionInstances);
const revokeInstanceMock = vi.mocked(revokeWebCompanionInstance);
const syncMock = vi.mocked(startWebCompanionSyncTask);
const enableMock = vi.mocked(setAccountEnabled);
const deleteMock = vi.mocked(deleteAccount);

function makeWebAccount(
  id: string,
  status: AccountStatus,
  overrides: {
    siteId?: string;
    provider?: string;
    displayName?: string;
    identifier?: string;
    lastErrorMessage?: string | null;
    syncedSessionCount?: number | null;
  } = {},
): AccountView {
  return {
    ...(overrides.syncedSessionCount !== undefined
      ? { synced_session_count: overrides.syncedSessionCount }
      : {}),
    account: {
      id,
      domain: "web",
      provider: overrides.provider ?? "google",
      auth_type: "companion_bridge",
      display_name: overrides.displayName ?? `Account ${id}`,
      account_identifier: overrides.identifier ?? `${id}@gmail.com`,
      avatar_url: null,
      status,
      last_verified_at: "2026-12-10T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: overrides.lastErrorMessage ?? null,
      metadata_json: null,
      created_at: "2026-12-10T09:00:00Z",
      updated_at: "2026-12-10T10:00:00Z",
    },
    web_sync: {
      account_id: id,
      site_id: overrides.siteId ?? "gemini-web",
      source_id: `src-${id}`,
      last_synced_at: "2026-12-10T10:00:00Z",
    },
  };
}

const DEFAULT_STATUS: WebBridgeStatusView = {
  server_id: "srv-1",
  running: true,
  port: 47329,
  diagnostic: null,
  extension_dir: "/Users/demo/code/extensions/web-companion/dist",
  paired_instance_count: 1,
  online_instance_count: 1,
  pairing_code_pending: false,
};

const DEFAULT_INSTANCES: WebCompanionInstanceView[] = [
  {
    instance_id: "inst-chrome-work",
    browser: "Chrome",
    profile_label: "Work",
    extension_version: "0.1.0",
    paired_at: "2026-12-10T08:00:00Z",
    last_seen_at: "2026-12-10T10:00:00Z",
    online: true,
  },
];

let queryClient: QueryClient;

function Harness({
  accounts,
  onAccountsChanged = vi.fn(),
  onSyncAccount,
  loading = false,
  error = null,
}: {
  accounts: AccountView[];
  onAccountsChanged?: () => void | Promise<void>;
  onSyncAccount?: (account: AccountView) => Promise<void> | void;
  loading?: boolean;
  error?: string | null;
}) {
  const { t } = useI18n();
  return (
    <QueryClientProvider client={queryClient}>
      <WebAccountManagerDialog
        accounts={accounts}
        error={error}
        loading={loading}
        onAccountsChanged={onAccountsChanged}
        onClose={vi.fn()}
        onSyncAccount={onSyncAccount}
        open
        t={t}
      />
    </QueryClientProvider>
  );
}

function cardFor(id: string): HTMLElement {
  const node = document.querySelector<HTMLElement>(
    `[data-testid="web-account-card"][data-account-id="${id}"]`,
  );
  if (!node) {
    throw new Error(`card ${id} not found`);
  }
  return node;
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

describe("WebAccountManagerDialog", () => {
  beforeEach(() => {
    useNotificationStore.getState().clear();
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
    queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: false, gcTime: 0 },
      },
    });
    statusMock.mockReset().mockResolvedValue(DEFAULT_STATUS);
    setPortMock.mockReset().mockResolvedValue({ ...DEFAULT_STATUS, port: 48001 });
    generateCodeMock.mockReset().mockResolvedValue({
      code: "1234-5678",
      expires_in_seconds: 300,
    });
    listInstancesMock.mockReset().mockResolvedValue(DEFAULT_INSTANCES);
    revokeInstanceMock.mockReset().mockResolvedValue(true);
    syncMock.mockReset().mockResolvedValue({ id: "task-sync" } as never);
    enableMock.mockReset();
    deleteMock.mockReset();
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    cleanup();
    vi.unstubAllGlobals();
  });

  it("renders companion bridge status, generates 8-digit pairing code, and copies extension dir", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    render(
      <I18nProvider>
        <Harness accounts={[]} />
      </I18nProvider>,
    );

    const bridgeSection = await screen.findByTestId(
      "web-companion-bridge-section",
    );
    expect(await within(bridgeSection).findByText("监听中")).toBeTruthy();
    expect(within(bridgeSection).getByText("127.0.0.1:47329")).toBeTruthy();
    expect(
      within(bridgeSection).getByText("~/code/extensions/web-companion/dist"),
    ).toBeTruthy();

    fireEvent.click(
      within(bridgeSection).getByRole("button", { name: "复制扩展目录" }),
    );
    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(
        "/Users/demo/code/extensions/web-companion/dist",
      ),
    );

    fireEvent.click(
      within(bridgeSection).getByRole("button", { name: "生成配对码" }),
    );
    const codeBox = await screen.findByTestId(
      "web-companion-pairing-code-box",
    );
    expect(codeBox.textContent).toContain("1234-5678");
    expect(codeBox.textContent).toContain("05:00");

    fireEvent.click(within(codeBox).getByRole("button", { name: "复制配对码" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("1234-5678"));
  });

  it("shows port conflict diagnostic, updates port, and revokes paired instances", async () => {
    statusMock.mockResolvedValue({
      ...DEFAULT_STATUS,
      running: false,
      diagnostic: "local web bridge could not bind 127.0.0.1:47329: address in use",
    });
    const onAccountsChanged = vi.fn();

    render(
      <I18nProvider>
        <Harness accounts={[]} onAccountsChanged={onAccountsChanged} />
      </I18nProvider>,
    );

    const bridgeSection = await screen.findByTestId(
      "web-companion-bridge-section",
    );
    expect(await within(bridgeSection).findByText("端口被占用")).toBeTruthy();
    expect(
      within(bridgeSection).getByText(/address in use/),
    ).toBeTruthy();

    fireEvent.click(
      within(bridgeSection).getByRole("button", { name: "修改端口" }),
    );
    fireEvent.change(within(bridgeSection).getByLabelText("回环端口"), {
      target: { value: "48001" },
    });
    fireEvent.click(
      within(bridgeSection).getByRole("button", { name: "应用端口" }),
    );
    await waitFor(() => expect(setPortMock).toHaveBeenCalledWith(48001));

    const instanceRow = await screen.findByTestId("web-companion-instance-row");
    expect(instanceRow.textContent).toContain("Chrome · Work");
    expect(instanceRow.textContent).toContain("在线");

    fireEvent.click(
      within(instanceRow).getByRole("button", { name: /解绑 Chrome · Work/ }),
    );
    await waitFor(() =>
      expect(revokeInstanceMock).toHaveBeenCalledWith("inst-chrome-work"),
    );
    expect(onAccountsChanged).toHaveBeenCalled();
  });

  it("groups discovered companion accounts by site and shows session counts", async () => {
    const accounts = [
      makeWebAccount("acc-gemini-1", "active", {
        siteId: "gemini-web",
        identifier: "alice@gmail.com",
        syncedSessionCount: 42,
      }),
      makeWebAccount("acc-chatgpt-1", "disabled", {
        siteId: "chatgpt-web",
        provider: "openai",
        identifier: "work@openai.com",
      }),
    ];

    render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    expect(screen.getByRole("heading", { name: "Gemini" })).toBeDefined();
    expect(screen.getByRole("heading", { name: "ChatGPT" })).toBeDefined();

    const geminiCard = cardFor("acc-gemini-1");
    expect(within(geminiCard).getByText("浏览器伴侣")).toBeDefined();
    expect(within(geminiCard).getByText("在线")).toBeDefined();
    expect(within(geminiCard).getByText("已同步 42 个会话")).toBeDefined();
  });

  it("triggers companion sync, toggles enabled switch, and unbinds with keep vs purge choice", async () => {
    const onAccountsChanged = vi.fn();
    const onSyncAccount = vi.fn();
    enableMock.mockResolvedValue(makeWebAccount("acc-1", "disabled"));
    deleteMock.mockResolvedValue({
      account_id: "acc-1",
      purged_history: true,
      removed_credentials: false,
      removed_profile_directory: false,
    });

    render(
      <I18nProvider>
        <Harness
          accounts={[
            makeWebAccount("acc-1", "active", {
              siteId: "gemini-web",
              identifier: "alice@gmail.com",
            }),
          ]}
          onAccountsChanged={onAccountsChanged}
          onSyncAccount={onSyncAccount}
        />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "立即同步" }),
    );
    await waitFor(() => expect(onSyncAccount).toHaveBeenCalledTimes(1));

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("switch", { name: "启用" }),
    );
    await waitFor(() =>
      expect(enableMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        enabled: false,
      }),
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "解绑" }),
    );
    const confirmDialog = await screen.findByRole("dialog", {
      name: "解绑网页账号",
    });
    const purgeSwitch = within(confirmDialog).getByRole("switch");
    expect(purgeSwitch.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(purgeSwitch);
    expect(purgeSwitch.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "确认解绑" }),
    );
    await waitFor(() =>
      expect(deleteMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        purge_history: true,
      }),
    );
  });

  it("broadcasts load error via NotificationBanner", async () => {
    render(
      <I18nProvider>
        <Harness accounts={[]} error="sqlite locked" />
      </I18nProvider>,
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]?.tone).toBe("error");
      expect(notifications[0]?.message).toContain("sqlite locked");
    });
  });
});
