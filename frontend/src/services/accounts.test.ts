import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createAccount,
  deleteAccount,
  getAccount,
  listAccounts,
  listWebAccounts,
  setAccountEnabled,
  syncAllWebAccounts,
  syncWebAccount,
  updateAccount,
  verifyAccount,
} from "./accounts";
import type {
  AccountDeleteResult,
  AccountVerifyResult,
  AccountView,
} from "../types/accounts";

const invokeMock = vi.hoisted(() => vi.fn());
const syncConversationsMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

vi.mock("./conversations", () => ({
  syncConversations: syncConversationsMock,
}));

function makeAccountView(overrides: Partial<AccountView> = {}): AccountView {
  return {
    account: {
      id: "acc-1",
      domain: "web",
      provider: "openai",
      auth_type: "browser_profile",
      display_name: "ChatGPT Work",
      account_identifier: "work@example.com",
      avatar_url: null,
      status: "active",
      last_verified_at: "2026-11-25T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-11-25T09:00:00Z",
      updated_at: "2026-11-25T10:00:00Z",
      ...overrides.account,
    },
    web_sync: {
      account_id: "acc-1",
      site_id: "chatgpt-web",
      browser_engine: "chrome",
      browser_binary_stored_path: null,
      profile_stored_path: "~/.assetiweave/web-profiles/acc-1",
      source_id: "src-chatgpt-1",
      keep_alive_enabled: false,
      keep_alive_interval_hours: 24,
      last_synced_at: "2026-11-25T10:00:00Z",
      ...overrides.web_sync,
    },
  };
}

describe("account services", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    syncConversationsMock.mockReset();
    if (typeof window !== "undefined") {
      Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
      Reflect.deleteProperty(window, "__TAURI__");
    }
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("lists accounts preserving domain filter and provides web domain helper", async () => {
    const view = makeAccountView();
    invokeMock.mockResolvedValue([view]);

    await expect(listWebAccounts({ status: "active" })).resolves.toEqual([
      view,
    ]);
    expect(invokeMock).toHaveBeenCalledWith("list_accounts", {
      params: {
        domain: "web",
        provider: null,
        site_id: null,
        status: "active",
      },
    });

    await expect(
      listAccounts({ domain: "acp", provider: " codex " }),
    ).resolves.toEqual([view]);
    expect(invokeMock).toHaveBeenLastCalledWith("list_accounts", {
      params: {
        domain: "acp",
        provider: "codex",
        site_id: null,
        status: null,
      },
    });
  });

  it("returns empty list in non-Tauri browser preview when invoke is unavailable", async () => {
    invokeMock.mockRejectedValue(new Error("tauri unavailable"));
    await expect(listWebAccounts()).resolves.toEqual([]);
  });

  it("propagates errors in Tauri desktop runtime", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    const wireError = { code: "infra", message: "db error", retryable: false };
    invokeMock.mockRejectedValue(wireError);

    await expect(listWebAccounts()).rejects.toMatchObject(wireError);
  });

  it("delegates get, create, update, enable, verify, and delete with purge_history defaulting to false", async () => {
    const view = makeAccountView();
    const verifyResult: AccountVerifyResult = {
      account_id: "acc-1",
      status: "active",
      verified: true,
      error_code: null,
      message: null,
    };
    const deleteResult: AccountDeleteResult = {
      account_id: "acc-1",
      purged_history: false,
      removed_credentials: true,
      removed_profile_directory: false,
    };

    invokeMock.mockResolvedValueOnce(view);
    await expect(getAccount(" acc-1 ")).resolves.toEqual(view);
    expect(invokeMock).toHaveBeenLastCalledWith("get_account", {
      accountId: "acc-1",
    });

    invokeMock.mockResolvedValueOnce(view);
    await createAccount({
      domain: "web",
      provider: " openai ",
      auth_type: "browser_profile",
      display_name: " ChatGPT Work ",
      account_identifier: " work@example.com ",
      web: { site_id: "chatgpt-web" },
    });
    expect(invokeMock).toHaveBeenLastCalledWith("create_account", {
      params: {
        domain: "web",
        provider: "openai",
        auth_type: "browser_profile",
        display_name: "ChatGPT Work",
        account_identifier: "work@example.com",
        avatar_url: null,
        metadata_json: null,
        web: { site_id: "chatgpt-web" },
      },
    });

    invokeMock.mockResolvedValueOnce(view);
    await updateAccount({
      account_id: " acc-1 ",
      display_name: " Renamed ",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("update_account", {
      params: {
        account_id: "acc-1",
        display_name: "Renamed",
        account_identifier: undefined,
        avatar_url: undefined,
        metadata_json: undefined,
      },
    });

    invokeMock.mockResolvedValueOnce(view);
    await setAccountEnabled({ account_id: "acc-1", enabled: false });
    expect(invokeMock).toHaveBeenLastCalledWith("set_account_enabled", {
      params: { account_id: "acc-1", enabled: false },
    });

    invokeMock.mockResolvedValueOnce(verifyResult);
    await expect(verifyAccount(" acc-1 ")).resolves.toEqual(verifyResult);
    expect(invokeMock).toHaveBeenLastCalledWith("verify_account", {
      params: { account_id: "acc-1" },
    });

    invokeMock.mockResolvedValueOnce(deleteResult);
    await expect(deleteAccount({ account_id: " acc-1 " })).resolves.toEqual(
      deleteResult,
    );
    expect(invokeMock).toHaveBeenLastCalledWith("delete_account", {
      params: { account_id: "acc-1", purge_history: false },
    });
  });

  it("triggers single-account and all-account web sync via conversations sync bridge", async () => {
    const taskSnapshot = {
      id: "sync-task-1",
      status: "running",
    };
    syncConversationsMock.mockResolvedValue(taskSnapshot);

    await expect(
      syncWebAccount({ sourceId: " src-chatgpt-1 ", adapterId: "chatgpt-web" }),
    ).resolves.toEqual(taskSnapshot);
    expect(syncConversationsMock).toHaveBeenLastCalledWith({
      source_id: "src-chatgpt-1",
      adapter_id: "chatgpt-web",
      record_kind: "web",
      dry_run: false,
    });

    await expect(syncAllWebAccounts()).resolves.toEqual(taskSnapshot);
    expect(syncConversationsMock).toHaveBeenLastCalledWith({
      source_id: null,
      adapter_id: null,
      record_kind: "web",
      dry_run: false,
    });
  });

  it("validates required inputs before calling invoke", async () => {
    await expect(getAccount(" ")).rejects.toThrow("Account id is required");
    await expect(verifyAccount(" ")).rejects.toThrow("Account id is required");
    await expect(syncWebAccount({ sourceId: " " })).rejects.toThrow(
      "Web account source id is required",
    );
    expect(invokeMock).not.toHaveBeenCalled();
    expect(syncConversationsMock).not.toHaveBeenCalled();
  });
});
