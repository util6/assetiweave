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
      auth_type: "companion_bridge",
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
      source_id: `src-${id}`,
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
  onManageAccounts = vi.fn(),
  onOpenAccountsWorkspace,
}: {
  accounts: AccountView[];
  loading?: boolean;
  selectedSourceId?: string | null;
  syncRunning?: boolean;
  onSelectAccount?: (account: AccountView | null) => void;
  onSyncAccount?: (account: AccountView) => void;
  onSyncAll?: () => void;
  onManageAccounts?: () => void;
  onOpenAccountsWorkspace?: () => void;
}) {
  const { t } = useI18n();
  return (
    <WebAccountToolbarControl
      accounts={accounts}
      loading={loading}
      onManageAccounts={onManageAccounts}
      onOpenAccountsWorkspace={onOpenAccountsWorkspace}
      onSelectAccount={onSelectAccount}
      onSyncAccount={onSyncAccount}
      onSyncAll={onSyncAll}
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

  it("defaults to All Accounts with total count", () => {
    const accounts = [
      makeWebAccount("acc-1", "active", { identifier: "alice@openai.com" }),
      makeWebAccount("acc-2", "disabled", {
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
  });

  it("renders account statuses, brand icons, remote avatar precedence and fallback in dropdown", async () => {
    const accounts: AccountView[] = [
      makeWebAccount("acc-active", "active", {
        siteId: "chatgpt-web",
        provider: "openai",
        identifier: "active@openai.com",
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
      makeWebAccount("acc-gemini-plain", "active", {
        siteId: "gemini-web",
        provider: "google",
        identifier: "plain@gmail.com",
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

    for (const status of ["active", "disabled", "error"] as const) {
      expect(
        doc.querySelector(`[data-account-status="${status}"]`),
      ).not.toBeNull();
      expect(
        doc.querySelector(`[data-status-light="${status}"]`),
      ).not.toBeNull();
    }

    expect(screen.getByText("disabled@openai.com")).toBeDefined();
    expect(screen.getByText("error@mystery.com")).toBeDefined();

    // Brand SVGs for chatgpt-web & gemini-web
    expect(doc.body.innerHTML).toContain("M22.2819 9.8211");
    expect(doc.body.innerHTML).toContain("M20.616 10.835");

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

  it("supports account selection, quick sync, dropdown footer actions, and deep-link to Accounts workspace", async () => {
    const accounts = [
      makeWebAccount("1", "active", {
        siteId: "chatgpt-web",
        identifier: "alice@openai.com",
      }),
      makeWebAccount("2", "active", {
        siteId: "gemini-web",
        identifier: "bob@gmail.com",
      }),
    ];
    const onSelectAccount = vi.fn();
    const onSyncAccount = vi.fn();
    const onSyncAll = vi.fn();
    const onManageAccounts = vi.fn();
    const onOpenAccountsWorkspace = vi.fn();

    const { rerender } = render(
      <I18nProvider>
        <Harness
          accounts={accounts}
          onManageAccounts={onManageAccounts}
          onOpenAccountsWorkspace={onOpenAccountsWorkspace}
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
          onOpenAccountsWorkspace={onOpenAccountsWorkspace}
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

    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "在「账号」工作区中管理" }),
    );
    expect(onOpenAccountsWorkspace).toHaveBeenCalledTimes(1);

    // Switch back to All Accounts
    openAccountMenu();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /All Accounts/i }),
    );
    expect(onSelectAccount).toHaveBeenLastCalledWith(null);
  });

  it("shows empty loading or empty hint inside dropdown and disables sync triggers while syncing", async () => {
    const { rerender } = render(
      <I18nProvider>
        <Harness accounts={[]} loading syncRunning />
      </I18nProvider>,
    );

    const syncButton = screen.getByRole("button", {
      name: "Sync All",
    }) as HTMLButtonElement;
    expect(syncButton.disabled).toBe(true);

    openAccountMenu();
    expect(await screen.findByText("Loading web accounts…")).toBeDefined();

    rerender(
      <I18nProvider>
        <Harness accounts={[]} loading={false} syncRunning={false} />
      </I18nProvider>,
    );

    expect(await screen.findByText("No web accounts bound yet")).toBeDefined();
  });
});
