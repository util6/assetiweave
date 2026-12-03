/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, useI18n } from "../../../i18n/I18nProvider";
import type { AccountView } from "../../../types/accounts";
import { WebAccountReauthBanner } from "./WebAccountReauthBanner";

function makeReauthAccount(id: string, label: string): AccountView {
  return {
    account: {
      id,
      domain: "web",
      provider: "openai",
      auth_type: "browser_profile",
      display_name: label,
      account_identifier: `${id}@example.com`,
      avatar_url: null,
      status: "needs_reauth",
      last_verified_at: null,
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
    },
    web_sync: {
      account_id: id,
      site_id: "chatgpt-web",
      browser_engine: "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: `/tmp/${id}`,
      source_id: `src-${id}`,
      keep_alive_enabled: true,
      keep_alive_interval_hours: 24,
      last_synced_at: null,
    },
  };
}

function Harness({
  accounts,
  onVerify = vi.fn(),
  onManage = vi.fn(),
}: {
  accounts: AccountView[];
  onVerify?: (account: AccountView) => void | Promise<void>;
  onManage?: () => void;
}) {
  const { t } = useI18n();
  return (
    <WebAccountReauthBanner
      accounts={accounts}
      onManage={onManage}
      onVerify={onVerify}
      t={t}
    />
  );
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

describe("WebAccountReauthBanner", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("renders the count and joined account names", () => {
    render(
      <I18nProvider>
        <Harness
          accounts={[
            makeReauthAccount("acc-a", "Anna"),
            makeReauthAccount("acc-b", "Bob"),
          ]}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("2 个账号需要重新验证")).toBeDefined();
    expect(
      screen.getByText(
        "账号 acc-a@example.com、acc-b@example.com 的登录状态已失效，完成验证后即可继续同步。",
      ),
    ).toBeDefined();
  });

  it("verifies the clicked account", () => {
    const onVerify = vi.fn();
    const accounts = [makeReauthAccount("acc-a", "Anna")];

    render(
      <I18nProvider>
        <Harness accounts={accounts} onVerify={onVerify} />
      </I18nProvider>,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "立即验证账号 acc-a@example.com" }),
    );

    expect(onVerify).toHaveBeenCalledWith(accounts[0]);
  });

  it("collapses and expands the account list", () => {
    render(
      <I18nProvider>
        <Harness accounts={[makeReauthAccount("acc-a", "Anna")]} />
      </I18nProvider>,
    );

    const collapse = screen.getByRole("button", { name: "收起" });
    expect(collapse.getAttribute("aria-expanded")).toBe("true");

    fireEvent.click(collapse);

    expect(screen.queryByRole("listitem")).toBeNull();
    const expand = screen.getByRole("button", { name: "展开" });
    expect(expand.getAttribute("aria-expanded")).toBe("false");
    expect(screen.getByText("1 个账号需要重新验证")).toBeDefined();
  });

  it("renders nothing without accounts", () => {
    const { container } = render(
      <I18nProvider>
        <Harness accounts={[]} />
      </I18nProvider>,
    );

    expect(container.innerHTML).toBe("");
  });
});
