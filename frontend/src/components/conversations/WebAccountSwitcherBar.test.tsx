/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, useI18n } from "../../i18n/I18nProvider";
import type { AccountStatus, AccountView } from "../../types/accounts";
import { WebAccountSwitcherBar } from "./WebAccountSwitcherBar";

function makeWebAccount(
  id: string,
  status: AccountStatus,
  overrides: {
    siteId?: string;
    provider?: string;
    identifier?: string;
    displayName?: string;
    avatarUrl?: string | null;
  } = {},
): AccountView {
  const siteId = overrides.siteId ?? "chatgpt-web";
  return {
    account: {
      id,
      domain: "web",
      provider: overrides.provider ?? "openai",
      auth_type: "browser_profile",
      display_name: overrides.displayName ?? `Account ${id}`,
      account_identifier: overrides.identifier ?? `${id}@example.com`,
      avatar_url: overrides.avatarUrl ?? null,
      status,
      last_verified_at: "2026-11-25T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: id,
      site_id: siteId,
      browser_engine: "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: `~/.assetiweave/web-profiles/${id}`,
      source_id: `src-${id}`,
      keep_alive_enabled: false,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T10:00:00Z",
    },
  };
}

function Harness({
  accounts,
  selectedSourceId = null,
  syncRunning = false,
  onSelectAccount = vi.fn(),
  onSyncAccount = vi.fn(),
  onSyncAll = vi.fn(),
  onManageAccounts = vi.fn(),
}: {
  accounts: AccountView[];
  selectedSourceId?: string | null;
  syncRunning?: boolean;
  onSelectAccount?: (account: AccountView | null) => void;
  onSyncAccount?: (account: AccountView) => void;
  onSyncAll?: () => void;
  onManageAccounts?: () => void;
}) {
  const { t } = useI18n();
  return (
    <WebAccountSwitcherBar
      accounts={accounts}
      onManageAccounts={onManageAccounts}
      onSelectAccount={onSelectAccount}
      onSyncAccount={onSyncAccount}
      onSyncAll={onSyncAll}
      selectedSourceId={selectedSourceId}
      syncRunning={syncRunning}
      t={t}
    />
  );
}

describe("WebAccountSwitcherBar", () => {
  afterEach(() => {
    cleanup();
  });

  it("renders All Accounts and all five account health states", () => {
    const accounts: AccountView[] = [
      makeWebAccount("acc-active", "active", {
        siteId: "chatgpt-web",
        provider: "openai",
        identifier: "active@openai.com",
      }),
      makeWebAccount("acc-expiring", "expiring", {
        siteId: "gemini-web",
        provider: "google",
        identifier: "expiring@gmail.com",
      }),
      makeWebAccount("acc-reauth", "needs_reauth", {
        siteId: "qwen-web",
        provider: "qwen",
        identifier: "reauth@aliyun.com",
      }),
      makeWebAccount("acc-disabled", "disabled", {
        siteId: "chatgpt-web",
        provider: "openai",
        identifier: "disabled@openai.com",
      }),
      makeWebAccount("acc-error", "error", {
        siteId: "gemini-web",
        provider: "google",
        identifier: "error@gmail.com",
      }),
    ];

    const { container } = render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    expect(screen.getByTestId("web-account-switcher-bar")).toBeDefined();
    expect(
      screen
        .getByRole("button", { name: /All Accounts/i })
        .getAttribute("aria-pressed"),
    ).toBe("true");

    for (const status of [
      "active",
      "expiring",
      "needs_reauth",
      "disabled",
      "error",
    ] as const) {
      expect(
        container.querySelector(`[data-account-status="${status}"]`),
      ).not.toBeNull();
      expect(
        container.querySelector(`[data-status-light="${status}"]`),
      ).not.toBeNull();
    }

    expect(screen.getByText("active@openai.com")).toBeDefined();
    expect(screen.getByText("expiring@gmail.com")).toBeDefined();
    expect(screen.getByText("reauth@aliyun.com")).toBeDefined();
    expect(screen.getByText("disabled@openai.com")).toBeDefined();
    expect(screen.getByText("error@gmail.com")).toBeDefined();
  });

  it("switches selected account, triggers single/all sync, and opens account manager", () => {
    const accounts = [
      makeWebAccount("1", "active", {
        siteId: "chatgpt-web",
        identifier: "alice@openai.com",
      }),
      makeWebAccount("2", "needs_reauth", {
        siteId: "gemini-web",
        identifier: "bob@gmail.com",
      }),
    ];
    const onSelectAccount = vi.fn();
    const onSyncAccount = vi.fn();
    const onSyncAll = vi.fn();
    const onManageAccounts = vi.fn();

    const { rerender } = render(
      <I18nProvider>
        <Harness
          accounts={accounts}
          onManageAccounts={onManageAccounts}
          onSelectAccount={onSelectAccount}
          onSyncAccount={onSyncAccount}
          onSyncAll={onSyncAll}
          selectedSourceId={null}
        />
      </I18nProvider>,
    );

    expect(screen.queryByRole("button", { name: /Sync account/i })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /alice@openai\.com/i }));
    expect(onSelectAccount).toHaveBeenCalledWith(accounts[0]);

    rerender(
      <I18nProvider>
        <Harness
          accounts={accounts}
          onManageAccounts={onManageAccounts}
          onSelectAccount={onSelectAccount}
          onSyncAccount={onSyncAccount}
          onSyncAll={onSyncAll}
          selectedSourceId="src-1"
        />
      </I18nProvider>,
    );

    const syncSelectedBtn = screen.getByRole("button", {
      name: /Sync account alice@openai\.com/i,
    });
    fireEvent.click(syncSelectedBtn);
    expect(onSyncAccount).toHaveBeenCalledWith(accounts[0]);

    fireEvent.click(screen.getByRole("button", { name: "Sync All" }));
    expect(onSyncAll).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Manage Accounts" }));
    expect(onManageAccounts).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: /All Accounts/i }));
    expect(onSelectAccount).toHaveBeenLastCalledWith(null);
  });

  it("disables conflicting sync actions during sync while keeping account switching enabled", () => {
    const accounts = [
      makeWebAccount("1", "active", { identifier: "alice@openai.com" }),
    ];
    const onSelectAccount = vi.fn();

    render(
      <I18nProvider>
        <Harness
          accounts={accounts}
          onSelectAccount={onSelectAccount}
          selectedSourceId="src-1"
          syncRunning={true}
        />
      </I18nProvider>,
    );

    const syncAccountBtn = screen.getByRole("button", {
      name: /Sync account alice@openai\.com/i,
    }) as HTMLButtonElement;
    const syncAllBtn = screen.getByRole("button", {
      name: "Syncing...",
    }) as HTMLButtonElement;
    const allAccountsBtn = screen.getByRole("button", {
      name: /All Accounts/i,
    }) as HTMLButtonElement;
    const accountBtn = screen.getByRole("button", {
      name: /chatgpt-web · alice@openai\.com/i,
    }) as HTMLButtonElement;

    expect(syncAccountBtn.disabled).toBe(true);
    expect(syncAllBtn.disabled).toBe(true);
    expect(allAccountsBtn.disabled).toBe(false);
    expect(accountBtn.disabled).toBe(false);

    fireEvent.click(allAccountsBtn);
    expect(onSelectAccount).toHaveBeenCalledWith(null);
  });

  it("renders empty hint when no web accounts are bound", () => {
    render(
      <I18nProvider>
        <Harness accounts={[]} />
      </I18nProvider>,
    );

    expect(screen.getByText("No web accounts bound yet")).toBeDefined();
  });

  it("renders each web brand SVG and brand color when no remote avatar exists", () => {
    const accounts = [
      makeWebAccount("acc-chatgpt", "active", {
        siteId: "chatgpt-web",
        provider: "openai",
      }),
      makeWebAccount("acc-gemini", "active", {
        siteId: "gemini-web",
        provider: "google",
      }),
      makeWebAccount("acc-qwen", "active", {
        siteId: "qwen-web",
        provider: "qwen",
      }),
    ];

    const { container } = render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    const html = container.innerHTML;
    // Brand SVG paths are distinct per brand in the registry.
    expect(html).toContain("M22.2819 9.8211");
    expect(html).toContain("rgb(16, 163, 127)");
    expect(html).toContain("M20.616 10.835");
    expect(html).toContain("rgb(142, 117, 178)");
    expect(html).toContain("M19.713 2.825");
    expect(html).toContain("rgb(97, 92, 237)");
  });

  it("falls back to a generic globe for an unknown platform", () => {
    const accounts = [
      makeWebAccount("acc-unknown", "active", {
        siteId: "mystery-web",
        provider: "mystery",
      }),
    ];

    const { container } = render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    const accountButton = container.querySelector(
      '[data-account-id="acc-unknown"]',
    );
    expect(accountButton?.innerHTML).toContain("lucide-globe");
    expect(accountButton?.innerHTML).not.toContain("M22.2819 9.8211");
  });

  it("keeps the remote avatar ahead of the brand icon", () => {
    const accounts = [
      makeWebAccount("acc-avatar", "active", {
        siteId: "chatgpt-web",
        provider: "openai",
        avatarUrl: "https://cdn.example.com/avatar.png",
      }),
    ];

    const { container } = render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    expect(
      container.querySelector('img[src="https://cdn.example.com/avatar.png"]'),
    ).not.toBeNull();
    expect(container.innerHTML).not.toContain("M22.2819 9.8211");
  });

  it("falls back to the brand icon when the remote avatar fails to load", () => {
    const accounts = [
      makeWebAccount("acc-broken", "active", {
        siteId: "gemini-web",
        provider: "google",
        avatarUrl: "https://cdn.example.com/broken.png",
      }),
    ];

    const { container } = render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    const avatar = container.querySelector("img");
    expect(avatar).not.toBeNull();
    fireEvent.error(avatar!);

    expect(
      container.querySelector('img[src="https://cdn.example.com/broken.png"]'),
    ).toBeNull();
    expect(container.innerHTML).toContain("M20.616 10.835");
    expect(container.innerHTML).toContain("rgb(142, 117, 178)");
  });
});
