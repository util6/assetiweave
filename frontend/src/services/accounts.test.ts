import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createAccount,
  deleteAccount,
  getAccount,
  importWebAccountFromBrowserProfile,
  importWebAccountFromManualInput,
  listAccounts,
  listSystemBrowserProfiles,
  listWebAccounts,
  setAccountEnabled,
  setWebAccountKeepalive,
  startWebAccountBrowserImportTask,
  startWebAccountLogin,
  startWebAccountVerifyTask,
  startWebAccountsSyncTask,
  syncAllWebAccounts,
  syncWebAccount,
  updateAccount,
  verifyAccount,
} from "./accounts";
import type {
  AccountDeleteResult,
  AccountVerifyResult,
  AccountView,
  SystemBrowserProfileView,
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

function rawTaskView(
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    id: "task-1",
    kind: "webaccountlogin",
    title: "Web account login",
    state: "running",
    started_at: "2026-12-02T08:00:00Z",
    revision: 3,
    stages: [],
    metrics: [],
    failures: [],
    ...overrides,
  };
}

function makeBrowserProfile(
  overrides: Partial<SystemBrowserProfileView> = {},
): SystemBrowserProfileView {
  return {
    browser_engine: "chrome",
    profile_id: "Profile 1",
    profile_name: "Work",
    account_email: "work@example.com",
    avatar_hint: null,
    is_default_browser: true,
    is_last_used: false,
    ...overrides,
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

  it("routes single-account sync through the conversations bridge", async () => {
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
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("routes batch sync through the unified task command", async () => {
    invokeMock.mockResolvedValue(rawTaskView({ kind: "webaccountsync" }));

    const task = await syncAllWebAccounts();

    expect(task.id).toBe("task-1");
    expect(task.kind).toBe("webaccountsync");
    expect(invokeMock).toHaveBeenLastCalledWith(
      "start_web_accounts_sync_task",
      {
        params: {
          account_ids: [],
          site_id: null,
          mode: "incremental",
          allow_interactive: null,
        },
      },
    );
    expect(syncConversationsMock).not.toHaveBeenCalled();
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

describe("web account command wrappers", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    syncConversationsMock.mockReset();
    if (typeof window !== "undefined") {
      Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
      Reflect.deleteProperty(window, "__TAURI__");
    }
  });

  it("lists system browser profiles with a zero-argument invoke", async () => {
    const profiles = [
      makeBrowserProfile(),
      makeBrowserProfile({
        browser_engine: "edge",
        profile_id: "Default",
        is_last_used: true,
      }),
    ];
    invokeMock.mockResolvedValue(profiles);

    await expect(listSystemBrowserProfiles()).resolves.toEqual(profiles);
    expect(invokeMock).toHaveBeenCalledWith("list_system_browser_profiles");
  });

  it("starts web account login with trimmed fields and normalizes the task view", async () => {
    invokeMock.mockResolvedValue(rawTaskView());

    const task = await startWebAccountLogin({
      site_id: " chatgpt-web ",
      account_id: "  ",
      display_name: " Work ",
      keep_alive_enabled: true,
    });

    expect(invokeMock).toHaveBeenCalledWith("start_web_account_login", {
      params: {
        site_id: "chatgpt-web",
        account_id: null,
        target_url: null,
        display_name: "Work",
        keep_alive_enabled: true,
      },
    });
    expect(task.id).toBe("task-1");
    expect(task.state).toBe("running");
    expect(task.started_at).toBe("2026-12-02T08:00:00Z");
    expect(task.revision).toBe(3);
    expect(task.stages).toEqual([]);
  });

  it("starts batch sync with defaults and honors explicit filters", async () => {
    invokeMock.mockResolvedValue(rawTaskView({ kind: "webaccountsync" }));

    await startWebAccountsSyncTask();
    expect(invokeMock).toHaveBeenLastCalledWith(
      "start_web_accounts_sync_task",
      {
        params: {
          account_ids: [],
          site_id: null,
          mode: "incremental",
          allow_interactive: null,
        },
      },
    );

    await startWebAccountsSyncTask({
      account_ids: [" acc-1 ", "acc-1", "acc-2"],
      site_id: " chatgpt-web ",
      mode: "full",
      allow_interactive: true,
    });
    expect(invokeMock).toHaveBeenLastCalledWith(
      "start_web_accounts_sync_task",
      {
        params: {
          account_ids: ["acc-1", "acc-2"],
          site_id: "chatgpt-web",
          mode: "full",
          allow_interactive: true,
        },
      },
    );
  });

  it("merges single site_id into site_ids when importing from a browser profile", async () => {
    const importResult = {
      browser_engine: "chrome",
      profile_id: "Profile 1",
      items: [],
      created_count: 1,
      merged_count: 0,
      failed_count: 0,
      task_id: "task-9",
    };
    invokeMock.mockResolvedValue(importResult);

    await expect(
      importWebAccountFromBrowserProfile({
        browser_engine: "chrome",
        profile_id: " Profile 1 ",
        site_ids: ["chatgpt-web", " chatgpt-web "],
        site_id: "gemini-web",
      }),
    ).resolves.toEqual(importResult);

    expect(invokeMock).toHaveBeenLastCalledWith(
      "import_web_account_from_browser_profile",
      {
        params: {
          browser_engine: "chrome",
          profile_id: "Profile 1",
          site_ids: ["chatgpt-web", "gemini-web"],
          site_id: "gemini-web",
          keep_alive_enabled: false,
        },
      },
    );
  });

  it("starts a browser import task and returns the unified task view", async () => {
    invokeMock.mockResolvedValue(rawTaskView({ kind: "webaccountimport" }));

    const task = await startWebAccountBrowserImportTask({
      browser_engine: "edge",
      profile_id: "Default",
      site_ids: [],
      site_id: "qwen-web",
      keep_alive_enabled: true,
    });

    expect(invokeMock).toHaveBeenCalledWith(
      "start_web_account_browser_import_task",
      {
        params: {
          browser_engine: "edge",
          profile_id: "Default",
          site_ids: ["qwen-web"],
          site_id: "qwen-web",
          keep_alive_enabled: true,
        },
      },
    );
    expect(task.kind).toBe("webaccountimport");
  });

  it("imports a manual credential trimming input and defaulting format to null", async () => {
    const view = makeAccountView();
    invokeMock.mockResolvedValue({
      account: view,
      created: true,
      format: "curl",
    });

    await importWebAccountFromManualInput({
      site_id: " chatgpt-web ",
      input: "  curl 'https://chatgpt.com' -H 'cookie: a=b'  ",
      display_name: " ",
    });

    expect(invokeMock).toHaveBeenCalledWith(
      "import_web_account_from_manual_input",
      {
        params: {
          site_id: "chatgpt-web",
          input: "curl 'https://chatgpt.com' -H 'cookie: a=b'",
          format: null,
          display_name: null,
          keep_alive_enabled: false,
        },
      },
    );
  });

  it("sets keepalive with an optional interval defaulting to null", async () => {
    const view = makeAccountView();
    invokeMock.mockResolvedValue(view);

    await setWebAccountKeepalive({ account_id: " acc-1 ", enabled: true });
    expect(invokeMock).toHaveBeenLastCalledWith("set_web_account_keepalive", {
      params: { account_id: "acc-1", enabled: true, interval_hours: null },
    });

    await setWebAccountKeepalive({
      account_id: "acc-1",
      enabled: false,
      interval_hours: 12,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("set_web_account_keepalive", {
      params: { account_id: "acc-1", enabled: false, interval_hours: 12 },
    });
  });

  it("starts a verify task with the cleaned account id", async () => {
    invokeMock.mockResolvedValue(rawTaskView({ kind: "accountverify" }));

    const task = await startWebAccountVerifyTask({ account_id: " acc-1 " });

    expect(invokeMock).toHaveBeenCalledWith("start_web_account_verify_task", {
      params: { account_id: "acc-1" },
    });
    expect(task.kind).toBe("accountverify");
  });

  it("rejects missing required inputs without invoking commands", async () => {
    await expect(startWebAccountLogin({ site_id: " " })).rejects.toThrow(
      "Web account site id is required",
    );
    await expect(
      importWebAccountFromBrowserProfile({
        browser_engine: "chrome",
        profile_id: " ",
      }),
    ).rejects.toThrow("Browser profile id is required");
    await expect(
      startWebAccountBrowserImportTask({
        browser_engine: "chrome",
        profile_id: " ",
      }),
    ).rejects.toThrow("Browser profile id is required");
    await expect(
      importWebAccountFromManualInput({ site_id: " ", input: "x" }),
    ).rejects.toThrow("Web account site id is required");
    await expect(
      importWebAccountFromManualInput({ site_id: "chatgpt-web", input: "  " }),
    ).rejects.toThrow("Manual credential input is required");
    await expect(
      setWebAccountKeepalive({ account_id: " ", enabled: true }),
    ).rejects.toThrow("Account id is required");
    await expect(
      startWebAccountVerifyTask({ account_id: " " }),
    ).rejects.toThrow("Account id is required");

    expect(invokeMock).not.toHaveBeenCalled();
  });
});
