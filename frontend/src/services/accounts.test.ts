import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createAccount,
  decodeWebCompanionSyncResult,
  deleteAccount,
  generateLocalWebBridgePairingCode,
  getAccount,
  getLocalWebBridgeStatus,
  listAccounts,
  listWebAccounts,
  listWebCompanionInstances,
  revokeWebCompanionInstance,
  setAccountEnabled,
  setLocalWebBridgePort,
  startWebCompanionSyncTask,
  updateAccount,
  verifyAccount,
} from "./accounts";
import type {
  AccountDeleteResult,
  AccountVerifyResult,
  AccountView,
  WebBridgePairingCodeView,
  WebBridgeStatusView,
  WebCompanionInstanceView,
} from "../types/accounts";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

function makeAccountView(overrides: Partial<AccountView> = {}): AccountView {
  return {
    account: {
      id: "acc-1",
      domain: "web",
      provider: "google",
      auth_type: "companion_bridge",
      display_name: "Alice",
      account_identifier: "alice@gmail.com",
      avatar_url: null,
      status: "active",
      last_verified_at: "2026-12-10T10:00:00Z",
      expires_at: null,
      last_error_code: null,
      last_error_message: null,
      metadata_json: null,
      created_at: "2026-12-10T09:00:00Z",
      updated_at: "2026-12-10T10:00:00Z",
      ...overrides.account,
    },
    web_sync: {
      account_id: "acc-1",
      site_id: "gemini-web",
      source_id: "src-gemini-1",
      last_synced_at: "2026-12-10T10:00:00Z",
      ...overrides.web_sync,
    },
  };
}

function rawTaskView(
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    id: "task-1",
    kind: "WebCompanionSync",
    title: "同步网页伴侣账号",
    state: "running",
    started_at: "2026-12-10T08:00:00Z",
    revision: 2,
    stages: [],
    metrics: [],
    failures: [],
    ...overrides,
  };
}

describe("decodeWebCompanionSyncResult", () => {
  it("narrows a well-formed companion sync task result", () => {
    const raw = {
      outcome: "companion_offline",
      task_id: null,
      settlement_status: null,
      site_reports: [],
      site_ids: [],
    };
    expect(decodeWebCompanionSyncResult(raw)).toEqual(raw);
  });

  it("returns null for non-companion or malformed payloads", () => {
    for (const raw of [null, undefined, "bad", [], {}, { outcome: 42 }]) {
      expect(decodeWebCompanionSyncResult(raw)).toBeNull();
    }
  });
});

describe("account services", () => {
  beforeEach(() => {
    invokeMock.mockReset();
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
      removed_credentials: false,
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
      provider: " google ",
      auth_type: "companion_bridge",
      display_name: " Alice ",
      account_identifier: " alice@gmail.com ",
      web: { site_id: "gemini-web" },
    });
    expect(invokeMock).toHaveBeenLastCalledWith("create_account", {
      params: {
        domain: "web",
        provider: "google",
        auth_type: "companion_bridge",
        display_name: "Alice",
        account_identifier: "alice@gmail.com",
        avatar_url: null,
        metadata_json: null,
        web: { site_id: "gemini-web" },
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

  it("validates required inputs before calling invoke", async () => {
    await expect(getAccount(" ")).rejects.toThrow("Account id is required");
    await expect(verifyAccount(" ")).rejects.toThrow("Account id is required");
    await expect(revokeWebCompanionInstance(" ")).rejects.toThrow(
      "Companion instance id is required",
    );
    await expect(setLocalWebBridgePort(80)).rejects.toThrow("1024 and 65535");
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("web companion bridge service wrappers", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    if (typeof window !== "undefined") {
      Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
      Reflect.deleteProperty(window, "__TAURI__");
    }
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("queries and updates local web bridge status, pairing code, and instances", async () => {
    const status: WebBridgeStatusView = {
      server_id: "srv-1",
      running: true,
      port: 47329,
      diagnostic: null,
      extension_dir: "/repo/extensions/web-companion/dist",
      paired_instance_count: 1,
      online_instance_count: 1,
      pairing_code_pending: false,
    };
    const code: WebBridgePairingCodeView = {
      code: "1234-5678",
      expires_in_seconds: 300,
    };
    const instances: WebCompanionInstanceView[] = [
      {
        instance_id: "inst-1",
        browser: "Chrome",
        profile_label: "Work",
        extension_version: "0.1.0",
        paired_at: "2026-12-10T09:00:00Z",
        last_seen_at: "2026-12-10T10:00:00Z",
        online: true,
      },
    ];

    invokeMock.mockResolvedValueOnce(status);
    await expect(getLocalWebBridgeStatus()).resolves.toEqual(status);
    expect(invokeMock).toHaveBeenLastCalledWith("get_local_web_bridge_status");

    invokeMock.mockResolvedValueOnce({ ...status, port: 48000 });
    await expect(setLocalWebBridgePort(48000)).resolves.toMatchObject({
      port: 48000,
    });
    expect(invokeMock).toHaveBeenLastCalledWith("set_local_web_bridge_port", {
      port: 48000,
    });

    invokeMock.mockResolvedValueOnce(code);
    await expect(generateLocalWebBridgePairingCode()).resolves.toEqual(code);
    expect(invokeMock).toHaveBeenLastCalledWith(
      "generate_local_web_bridge_pairing_code",
    );

    invokeMock.mockResolvedValueOnce(instances);
    await expect(listWebCompanionInstances()).resolves.toEqual(instances);
    expect(invokeMock).toHaveBeenLastCalledWith("list_web_companion_instances");

    invokeMock.mockResolvedValueOnce(true);
    await expect(revokeWebCompanionInstance(" inst-1 ")).resolves.toBe(true);
    expect(invokeMock).toHaveBeenLastCalledWith(
      "revoke_web_companion_instance",
      { instanceId: "inst-1" },
    );
  });

  it("starts companion sync tasks with cleaned filters and normalizes the task view", async () => {
    invokeMock.mockResolvedValue(rawTaskView());

    const task = await startWebCompanionSyncTask({
      site_ids: [" gemini-web ", "gemini-web", " "],
      account_identifiers: [" alice@gmail.com ", ""],
      mode: "incremental",
    });

    expect(invokeMock).toHaveBeenCalledWith("start_web_companion_sync_task", {
      params: {
        site_ids: ["gemini-web"],
        account_identifiers: ["alice@gmail.com"],
        mode: "incremental",
      },
    });
    expect(task.id).toBe("task-1");
    expect(task.state).toBe("running");

    await startWebCompanionSyncTask();
    expect(invokeMock).toHaveBeenLastCalledWith(
      "start_web_companion_sync_task",
      {
        params: {
          site_ids: [],
          account_identifiers: null,
          mode: "incremental",
        },
      },
    );
  });
});
