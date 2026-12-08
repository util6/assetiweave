/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, useI18n } from "../../../i18n/I18nProvider";
import type { AccountStatus, AccountView } from "../../../types/accounts";
import { WebAccountToolbarControl } from "./WebAccountToolbarControl";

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
  loading = false,
  selectedSourceId = null,
  syncRunning = false,
  onSelectAccount = vi.fn(),
  onSyncAccount = vi.fn(),
  onSyncAll = vi.fn(),
  onVerifyAccount = vi.fn(),
  onManageAccounts = vi.fn(),
}: {
  accounts: AccountView[];
  loading?: boolean;
  selectedSourceId?: string | null;
  syncRunning?: boolean;
  onSelectAccount?: (account: AccountView | null) => void;
  onSyncAccount?: (account: AccountView) => void;
  onSyncAll?: () => void;
  onVerifyAccount?: (account: AccountView) => void;
  onManageAccounts?: () => void;
}) {
  const { t } = useI18n();
  return (
    <WebAccountToolbarControl
      accounts={accounts}
      loading={loading}
      onManageAccounts={onManageAccounts}
      onSelectAccount={onSelectAccount}
      onSyncAccount={onSyncAccount}
      onSyncAll={onSyncAll}
      onVerifyAccount={onVerifyAccount}
      selectedSourceId={selectedSourceId}
      syncRunning={syncRunning}
      t={t}
    />
  );
}

function openAccountMenu() {
  const trigger = screen.getByRole("button", { name: "Web account switcher" });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
}

describe("WebAccountToolbarControl", () => {
  afterEach(() => {
    cleanup();
  });

  it("defaults to All Accounts with total count and reauth count badge", () => {
    const accounts = [
      makeWebAccount("acc-1", "active", { identifier: "alice@openai.com" }),
      makeWebAccount("acc-2", "needs_reauth", {
        siteId: "gemini-web",
        identifier: "bob@gmail.com",
      }),
    ];

    render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    const control = screen.getByTestId("web-account-toolbar-control");
    expect(control).toBeDefined();
    expect(control.textContent).toContain("All Accounts");
    expect(control.textContent).toContain("2");
    expect(screen.getByTestId("web-account-reauth-count").textContent).toBe(
      "1",
    );
  });

  it("renders all five health states, brand icons, remote avatar precedence and fallback in dropdown", async () => {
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
        avatarUrl: "https://cdn.example.com/avatar.png",
      }),
      makeWebAccount("acc-error", "error", {
        siteId: "mystery-web",
        provider: "mystery",
        identifier: "error@mystery.com",
      }),
      makeWebAccount("acc-broken", "active", {
        siteId: "gemini-web",
        provider: "google",
        identifier: "broken@gmail.com",
        avatarUrl: "https://cdn.example.com/broken.png",
      }),
    ];

    render(
      <I18nProvider>
        <Harness accounts={accounts} />
      </I18nProvider>,
    );

    openAccountMenu();

    await screen.findByText("active@openai.com");
    const doc = document;

    for (const status of [
      "active",
      "expiring",
      "needs_reauth",
      "disabled",
      "error",
    ] as const) {
      expect(
        doc.querySelector(`[data-account-status="${status}"]`),
      ).not.toBeNull();
      expect(
        doc.querySelector(`[data-status-light="${status}"]`),
      ).not.toBeNull();
    }

    expect(screen.getByText("expiring@gmail.com")).toBeDefined();
    expect(screen.getByText("reauth@aliyun.com")).toBeDefined();
    expect(screen.getByText("disabled@openai.com")).toBeDefined();
    expect(screen.getByText("error@mystery.com")).toBeDefined();
    expect(screen.getByText("Needs verification")).toBeDefined();

    // Brand SVGs for chatgpt-web, gemini-web, qwen-web
    expect(doc.body.innerHTML).toContain("M22.2819 9.8211");
    expect(doc.body.innerHTML).toContain("M20.616 10.835");
    expect(doc.body.innerHTML).toContain("M19.713 2.825");

    // Unknown platform falls back to generic Globe
    const unknownRow = doc.querySelector('[data-account-id="acc-error"]');
    expect(unknownRow?.innerHTML).toContain("lucide-globe");

    // Remote avatar takes precedence and falls back to brand SVG on error
    const avatarRow = doc.querySelector('[data-account-id="acc-disabled"]');
    expect(
      avatarRow?.querySelector('img[src="https://cdn.example.com/avatar.png"]'),
    ).not.toBeNull();
    expect(avatarRow?.innerHTML).not.toContain("M22.2819 9.8211");

    const brokenRow = doc.querySelector('[data-account-id="acc-broken"]');
    const brokenImg = brokenRow?.querySelector(
      'img[src="https://cdn.example.com/broken.png"]',
    );
    expect(brokenImg).not.toBeNull();
    fireEvent.error(brokenImg!);
    expect(
      brokenRow?.querySelector('img[src="https://cdn.example.com/broken.png"]'),
    ).toBeNull();
    expect(brokenRow?.innerHTML).toContain("M20.616 10.835");
  });

  it("triggers Verify now on needs_reauth accounts without selecting the account and closes the menu", async () => {
    const accounts = [
      makeWebAccount("acc-1", "active", { identifier: "alice@openai.com" }),
      makeWebAccount("acc-2", "needs_reauth", {
        siteId: "gemini-web",
        identifier: "bob@gmail.com",
      }),
    ];
    const onSelectAccount = vi.fn();
    const onVerifyAccount = vi.fn();

    render(
      <I18nProvider>
        <Harness
          accounts={accounts}
          onSelectAccount={onSelectAccount}
          onVerifyAccount={onVerifyAccount}
        />
      </I18nProvider>,
    );

    openAccountMenu();

    const verifyButton = await screen.findByRole("button", {
      name: "Verify account bob@gmail.com",
    });
    expect(verifyButton.textContent).toContain("Verify now");
    fireEvent.click(verifyButton);

    expect(onVerifyAccount).toHaveBeenCalledTimes(1);
    expect(onVerifyAccount).toHaveBeenCalledWith(accounts[1]);
    expect(onSelectAccount).not.toHaveBeenCalled();
    expect(
      screen.queryByRole("button", { name: "Verify account bob@gmail.com" }),
    ).toBeNull();
  });

  it("supports account selection, quick sync, dropdown footer actions, and manage accounts", async () => {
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

    // Quick sync button runs Sync All when no account is selected
    fireEvent.click(screen.getByRole("button", { name: "Sync All" }));
    expect(onSyncAll).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Manage Accounts" }));
    expect(onManageAccounts).toHaveBeenCalledTimes(1);

    // Select alice from dropdown
    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /alice@openai\.com/i }),
    );
    expect(onSelectAccount).toHaveBeenCalledWith(accounts[0]);

    // Rerender as selected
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

    const trigger = screen.getByRole("button", {
      name: "Web account switcher",
    });
    expect(trigger.textContent).toContain("alice@openai.com");
    expect(
      trigger.querySelector('[data-status-light="active"]'),
    ).not.toBeNull();

    // Quick sync button now targets alice
    fireEvent.click(
      screen.getByRole("button", { name: "Sync account alice@openai.com" }),
    );
    expect(onSyncAccount).toHaveBeenCalledWith(accounts[0]);

    // Footer actions in dropdown
    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", {
        name: /Sync account alice@openai\.com/i,
      }),
    );
    expect(onSyncAccount).toHaveBeenCalledTimes(2);

    openAccountMenu();
    fireEvent.click(await screen.findByRole("menuitem", { name: "Sync All" }));
    expect(onSyncAll).toHaveBeenCalledTimes(2);

    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Manage Accounts" }),
    );
    expect(onManageAccounts).toHaveBeenCalledTimes(2);

    // Switch back to All Accounts
    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /All Accounts/i }),
    );
    expect(onSelectAccount).toHaveBeenLastCalledWith(null);
  });

  it("disables sync and verify controls when syncRunning is true while keeping switcher and manage enabled", async () => {
    const accounts = [
      makeWebAccount("1", "active", { identifier: "alice@openai.com" }),
      makeWebAccount("2", "needs_reauth", {
        siteId: "gemini-web",
        identifier: "bob@gmail.com",
      }),
    ];

    render(
      <I18nProvider>
        <Harness
          accounts={accounts}
          selectedSourceId="src-1"
          syncRunning={true}
        />
      </I18nProvider>,
    );

    const quickSyncBtn = screen.getByRole("button", {
      name: "Sync account alice@openai.com",
    }) as HTMLButtonElement;
    const manageBtn = screen.getByRole("button", {
      name: "Manage Accounts",
    }) as HTMLButtonElement;
    const switcherBtn = screen.getByRole("button", {
      name: "Web account switcher",
    }) as HTMLButtonElement;

    expect(quickSyncBtn.disabled).toBe(true);
    expect(manageBtn.disabled).toBe(false);
    expect(switcherBtn.disabled).toBe(false);

    openAccountMenu();
    const verifyBtn = (await screen.findByRole("button", {
      name: "Verify account bob@gmail.com",
    })) as HTMLButtonElement;
    expect(verifyBtn.disabled).toBe(true);

    const syncItems = screen.getAllByRole("menuitem", { name: "Syncing..." });
    expect(syncItems.length).toBeGreaterThanOrEqual(1);
    for (const item of syncItems) {
      expect(item.getAttribute("aria-disabled")).toBe("true");
    }
  });

  it("shows empty hint inside dropdown when no web accounts are bound", async () => {
    render(
      <I18nProvider>
        <Harness accounts={[]} loading={false} />
      </I18nProvider>,
    );

    openAccountMenu();
    expect(await screen.findByText("No web accounts bound yet")).toBeDefined();
  });
});
