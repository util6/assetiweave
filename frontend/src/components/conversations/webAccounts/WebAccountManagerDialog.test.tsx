/* @vitest-environment jsdom */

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
import type { AccountStatus, AccountView } from "../../../types/accounts";
import { useNotificationStore } from "../../../store/notifications/notificationStore";
import { WebAccountManagerDialog } from "./WebAccountManagerDialog";

vi.mock("../../../services/accounts", () => ({
  deleteAccount: vi.fn(),
  setAccountEnabled: vi.fn(),
  setWebAccountKeepalive: vi.fn(),
  startWebAccountsSyncTask: vi.fn(),
  verifyAccount: vi.fn(),
}));

vi.mock("../../../services/taskCenterService", () => ({
  cancelPublicTask: vi.fn(),
  getPublicTask: vi.fn(),
}));

import {
  deleteAccount,
  setAccountEnabled,
  setWebAccountKeepalive,
  startWebAccountsSyncTask,
  verifyAccount,
} from "../../../services/accounts";

const verifyAccountMock = vi.mocked(verifyAccount);
const syncMock = vi.mocked(startWebAccountsSyncTask);
const keepaliveMock = vi.mocked(setWebAccountKeepalive);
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
    engine?: "chrome" | "edge" | null;
    keepAlive?: boolean;
    metadataJson?: string | null;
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
      provider: overrides.provider ?? "openai",
      auth_type: "browser_profile",
      display_name: overrides.displayName ?? `Account ${id}`,
      account_identifier: overrides.identifier ?? `${id}@example.com`,
      avatar_url: null,
      status,
      last_verified_at: "2026-11-25T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: overrides.lastErrorMessage ?? null,
      metadata_json: overrides.metadataJson ?? null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: id,
      site_id: overrides.siteId ?? "chatgpt-web",
      browser_engine:
        overrides.engine === undefined ? "chrome" : overrides.engine,
      browser_binary_stored_path: null,
      profile_stored_path: `~/.assetiweave/web-profiles/${id}`,
      source_id: `src-${id}`,
      keep_alive_enabled: overrides.keepAlive ?? false,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T10:00:00Z",
    },
  };
}

function Harness({
  accounts,
  onAccountsChanged = vi.fn(),
  loading = false,
  error = null,
}: {
  accounts: AccountView[];
  onAccountsChanged?: () => void | Promise<void>;
  loading?: boolean;
  error?: string | null;
}) {
  const { t } = useI18n();
  return (
    <WebAccountManagerDialog
      accounts={accounts}
      error={error}
      loading={loading}
      onAccountsChanged={onAccountsChanged}
      onClose={vi.fn()}
      open
      t={t}
    />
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
    verifyAccountMock.mockReset();
    syncMock.mockReset();
    keepaliveMock.mockReset();
    enableMock.mockReset();
    deleteMock.mockReset();
  });

  afterEach(() => {
    useNotificationStore.getState().clear();
    cleanup();
    vi.unstubAllGlobals();
  });

  it("groups cards by site with needs_reauth first and labels status and browser engine", () => {
    const accounts = [
      makeWebAccount("acc-chatgpt-plain", "active", {
        siteId: "chatgpt-web",
        displayName: "Zed",
      }),
      makeWebAccount("acc-chatgpt-reauth", "needs_reauth", {
        siteId: "chatgpt-web",
        displayName: "Anna",
        engine: "edge",
      }),
      makeWebAccount("acc-gemini", "expiring", {
        siteId: "gemini-web",
        provider: "google",
      }),
    ];

    render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    expect(screen.getByRole("heading", { name: "ChatGPT" })).toBeDefined();
    expect(screen.getByRole("heading", { name: "Gemini" })).toBeDefined();

    const cards = Array.from(
      document.querySelectorAll<HTMLElement>(
        '[data-testid="web-account-card"]',
      ),
    );
    expect(cards.map((card) => card.dataset.accountId)).toEqual([
      "acc-chatgpt-reauth",
      "acc-chatgpt-plain",
      "acc-gemini",
    ]);

    const reauthCard = cardFor("acc-chatgpt-reauth");
    expect(within(reauthCard).getByText("需验证")).toBeDefined();
    expect(within(reauthCard).getByText("Edge")).toBeDefined();
    expect(within(reauthCard).getByText("浏览器 Profile")).toBeDefined();

    const geminiCard = cardFor("acc-gemini");
    expect(within(geminiCard).getByText("即将过期")).toBeDefined();
    expect(within(geminiCard).getByText("Chrome")).toBeDefined();
  });

  it("shows the synced session count from the account read model", () => {
    render(
      <I18nProvider>
        <Harness
          accounts={[
            makeWebAccount("acc-1", "active", { syncedSessionCount: 42 }),
          ]}
        />
      </I18nProvider>,
    );

    expect(
      within(cardFor("acc-1")).getByText("已同步 42 个会话"),
    ).toBeDefined();
  });

  it("runs a connection test through verifyAccount and notifies success", async () => {
    const onAccountsChanged = vi.fn();
    verifyAccountMock.mockResolvedValue({
      account_id: "acc-1",
      status: "active",
      verified: true,
    });

    render(
      <I18nProvider>
        <Harness
          accounts={[makeWebAccount("acc-1", "active")]}
          onAccountsChanged={onAccountsChanged}
        />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "测试连接" }),
    );

    await waitFor(() => {
      expect(verifyAccountMock).toHaveBeenCalledWith("acc-1");
      expect(onAccountsChanged).toHaveBeenCalledTimes(1);
    });
    expect(useNotificationStore.getState().notifications[0]).toMatchObject({
      tone: "success",
      message: "连接测试通过。",
    });
  });

  it("routes verification failure to global notifications", async () => {
    verifyAccountMock.mockRejectedValue(new Error("token expired"));

    render(
      <I18nProvider>
        <Harness accounts={[makeWebAccount("acc-1", "active")]} />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "测试连接" }),
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "token expired",
      });
    });
  });

  it("starts a single-account sync task with the account id", async () => {
    const onAccountsChanged = vi.fn();
    syncMock.mockResolvedValue({ id: "task-sync" } as never);

    render(
      <I18nProvider>
        <Harness
          accounts={[makeWebAccount("acc-1", "active")]}
          onAccountsChanged={onAccountsChanged}
        />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "立即同步" }),
    );

    await waitFor(() => {
      expect(syncMock).toHaveBeenCalledWith({
        account_ids: ["acc-1"],
        allow_interactive: false,
      });
      expect(onAccountsChanged).toHaveBeenCalledTimes(1);
    });
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("resumes a needs_reauth account through the interactive sync pipeline", async () => {
    const onAccountsChanged = vi.fn();
    syncMock.mockResolvedValue({ id: "task-verify" } as never);

    render(
      <I18nProvider>
        <Harness
          accounts={[makeWebAccount("acc-1", "needs_reauth")]}
          onAccountsChanged={onAccountsChanged}
        />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "去验证" }),
    );

    await waitFor(() => {
      expect(syncMock).toHaveBeenCalledWith({
        account_ids: ["acc-1"],
        allow_interactive: true,
      });
      expect(onAccountsChanged).toHaveBeenCalledTimes(1);
    });
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("broadcasts errors to global notifications when starting sync or verify task fails", async () => {
    render(
      <I18nProvider>
        <Harness
          accounts={[
            makeWebAccount("acc-active", "active"),
            makeWebAccount("acc-reauth", "needs_reauth"),
          ]}
        />
      </I18nProvider>,
    );

    syncMock.mockRejectedValueOnce(new Error("sync start failed"));
    fireEvent.click(
      within(cardFor("acc-active")).getByRole("button", { name: "立即同步" }),
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "sync start failed",
      });
    });

    useNotificationStore.getState().clear();
    syncMock.mockRejectedValueOnce(new Error("verify start failed"));
    fireEvent.click(
      within(cardFor("acc-reauth")).getByRole("button", { name: "去验证" }),
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "verify start failed",
      });
    });
  });

  it("toggles keepalive with a 24h interval and toggles enabled state", async () => {
    keepaliveMock.mockResolvedValue(makeWebAccount("acc-1", "active"));
    enableMock.mockResolvedValue(makeWebAccount("acc-1", "disabled"));

    render(
      <I18nProvider>
        <Harness accounts={[makeWebAccount("acc-1", "active")]} />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("switch", { name: "24 小时保活" }),
    );
    await waitFor(() => {
      expect(keepaliveMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        enabled: true,
        interval_hours: 24,
      });
    });

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("switch", { name: "启用" }),
    );
    await waitFor(() => {
      expect(enableMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        enabled: false,
      });
    });
  });

  it("keeps local history by default when unbinding", async () => {
    const onAccountsChanged = vi.fn();
    deleteMock.mockResolvedValue({
      account_id: "acc-1",
      purged_history: false,
      removed_credentials: true,
      removed_profile_directory: false,
    });

    render(
      <I18nProvider>
        <Harness
          accounts={[makeWebAccount("acc-1", "active")]}
          onAccountsChanged={onAccountsChanged}
        />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "解绑" }),
    );
    expect(screen.getByText("解绑网页账号")).toBeDefined();
    expect(screen.getByText("默认保留本地历史网页记录。")).toBeDefined();

    // 清除历史选项由 Switch 原语承载，默认关闭且带可读标签。
    const purgeSwitch = screen.getByRole("switch", {
      name: "同时清除该账号的本地历史网页记录与隔离目录",
    });
    expect(purgeSwitch.getAttribute("aria-checked")).toBe("false");

    fireEvent.click(screen.getByRole("button", { name: "确认解绑" }));

    await waitFor(() => {
      expect(deleteMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        purge_history: false,
      });
      expect(onAccountsChanged).toHaveBeenCalledTimes(1);
    });
    expect(useNotificationStore.getState().notifications[0]).toMatchObject({
      tone: "success",
      message: "已解绑账号 acc-1@example.com。",
    });
  });

  it("passes purge_history true when the purge option is checked", async () => {
    deleteMock.mockResolvedValue({
      account_id: "acc-1",
      purged_history: true,
      removed_credentials: true,
      removed_profile_directory: true,
    });

    render(
      <I18nProvider>
        <Harness accounts={[makeWebAccount("acc-1", "active")]} />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "解绑" }),
    );
    const purgeSwitch = screen.getByRole("switch", {
      name: "同时清除该账号的本地历史网页记录与隔离目录",
    });
    fireEvent.click(purgeSwitch);
    expect(purgeSwitch.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "确认解绑" }));

    await waitFor(() => {
      expect(deleteMock).toHaveBeenCalledWith({
        account_id: "acc-1",
        purge_history: true,
      });
    });
  });

  it("routes unbind failures to global notifications and keeps the confirm dialog open", async () => {
    deleteMock.mockRejectedValue(new Error("account is in use"));

    render(
      <I18nProvider>
        <Harness accounts={[makeWebAccount("acc-1", "active")]} />
      </I18nProvider>,
    );

    fireEvent.click(
      within(cardFor("acc-1")).getByRole("button", { name: "解绑" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "确认解绑" }));

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "account is in use",
      });
    });
    expect(
      useNotificationStore
        .getState()
        .notifications.some((item) => item.tone === "success"),
    ).toBe(false);
    expect(screen.getByText("解绑网页账号")).toBeDefined();
  });

  it("renders loading and empty states and routes load errors to global notifications without inline alert DOM", async () => {
    const { rerender } = render(
      <I18nProvider>
        <Harness accounts={[]} loading />
      </I18nProvider>,
    );
    expect(screen.getByText("正在加载网页账号…")).toBeDefined();

    rerender(
      <I18nProvider>
        <Harness accounts={[]} error="network down" />
      </I18nProvider>,
    );
    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: "网页账号加载失败：network down",
      });
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByText("网页账号加载失败：network down")).toBeNull();
    expect(screen.queryByText("暂未绑定任何网页账号。")).toBeNull();

    rerender(
      <I18nProvider>
        <Harness accounts={[]} />
      </I18nProvider>,
    );
    expect(screen.getByText("暂未绑定任何网页账号。")).toBeDefined();
  });
});
