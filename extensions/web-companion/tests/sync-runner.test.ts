import { describe, expect, it, vi } from "vitest";
import { createSyncRunner } from "@/bridge/sync-runner";
import type {
  BridgeTask,
  IngestRequest,
  PollRequest,
  SyncConfig,
  TaskResultRequest,
} from "@/bridge/protocol";
import type { AccountSyncResult, DiscoveredAccount, SiteDriver } from "@/drivers/types";

function account(identifier: string): DiscoveredAccount {
  return {
    site_id: "gemini-web",
    account_identifier: identifier,
    display_name: null,
    avatar_url: null,
    handle: { slot: 0 },
  };
}

function fakeDriver(options: {
  accounts: DiscoveredAccount[];
  sync?: (acc: DiscoveredAccount, cursor: unknown) => AccountSyncResult;
  siteId?: string;
}): SiteDriver & { syncCalls: Array<[string, unknown]> } {
  const syncCalls: Array<[string, unknown]> = [];
  return {
    siteId: options.siteId ?? "gemini-web",
    syncCalls,
    async discoverAccounts() {
      return options.accounts;
    },
    async syncAccountIncremental(acc, cursor) {
      syncCalls.push([acc.account_identifier, cursor]);
      return (
        options.sync?.(acc, cursor) ?? {
          account: acc,
          sessions: [{ external_id: `c_${acc.account_identifier}` }],
          cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
          listed_sessions: 1,
          changed_sessions: 1,
          skipped_sessions: 0,
          error_code: null,
          error_message: null,
        }
      );
    },
  };
}

function config(overrides: Partial<SyncConfig> = {}): SyncConfig {
  return {
    enabled_sites: ["gemini-web"],
    disabled_accounts: [],
    cursors: [],
    ...overrides,
  };
}

function fakeClient() {
  return {
    baseUrl: () => "http://127.0.0.1:47329",
    hello: vi.fn(async (): Promise<never> => {
      throw new Error("unused");
    }),
    pair: vi.fn(async (_code: string): Promise<never> => {
      throw new Error("unused");
    }),
    poll: vi.fn(async (_request: PollRequest) => null),
    ingest: vi.fn(async (_request: IngestRequest) => ({
      account_id: "a1",
      imported_sessions: 1,
      changed_sessions: 1,
      skipped_sessions: 0,
    })),
    reportTaskResult: vi.fn(async (_taskId: string, _request: TaskResultRequest) => ({
      settled: true as const,
    })),
  };
}

describe("sync runner filtering", () => {
  it("skips sites that are not enabled by the desktop", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    const reports = await runner.run(config({ enabled_sites: [] }), null);

    expect(reports).toEqual([]);
    expect(driver.syncCalls).toEqual([]);
  });

  it("skips accounts the user disabled", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com"), account("bob@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    const reports = await runner.run(
      config({
        disabled_accounts: [{ site_id: "gemini-web", account_identifier: "BOB@x.com" }],
      }),
      null,
    );

    expect(driver.syncCalls.map(([email]) => email)).toEqual(["alice@x.com"]);
    expect(reports[0]).toMatchObject({ discovered_accounts: 2, synced_accounts: 1 });
  });

  it("restricts execution to the task site ids and account identifiers", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com"), account("bob@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });
    const task: BridgeTask = {
      task_id: "t1",
      site_ids: ["gemini-web"],
      account_identifiers: ["bob@x.com"],
      mode: "incremental",
    };

    await runner.run(config(), task);

    expect(driver.syncCalls.map(([email]) => email)).toEqual(["bob@x.com"]);
  });

  it("passes the per-account watermark cursor for incremental tasks", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.run(
      config({
        cursors: [
          {
            site_id: "gemini-web",
            account_identifier: "alice@x.com",
            cursor: { max_updated_at: "2020-01-01T00:00:00.000Z" },
          },
        ],
      }),
      null,
    );

    expect(driver.syncCalls[0][1]).toEqual({ max_updated_at: "2020-01-01T00:00:00.000Z" });
  });

  it("ignores the watermark for full mode tasks", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.run(
      config({
        cursors: [
          {
            site_id: "gemini-web",
            account_identifier: "alice@x.com",
            cursor: { max_updated_at: "2020-01-01T00:00:00.000Z" },
          },
        ],
      }),
      { task_id: "t1", site_ids: ["gemini-web"], mode: "full" },
    );

    expect(driver.syncCalls[0][1]).toBeNull();
  });
});

describe("sync runner ingest batching", () => {
  it("splits sessions into controlled batches and reports the final cursor", async () => {
    const sessions = Array.from({ length: 5 }, (_, index) => ({ external_id: `c_${index}` }));
    const driver = fakeDriver({
      accounts: [account("alice@x.com")],
      sync: (acc) => ({
        account: acc,
        sessions,
        cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
        listed_sessions: 5,
        changed_sessions: 5,
        skipped_sessions: 0,
        error_code: null,
        error_message: null,
      }),
    });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 2 });

    const reports = await runner.run(config(), null);

    expect(client.ingest).toHaveBeenCalledTimes(3);
    expect(client.ingest.mock.calls.map(([request]) => request.sessions.length)).toEqual([2, 2, 1]);
    expect(client.ingest.mock.calls[0][0].cursor).toBeUndefined();
    expect(client.ingest.mock.calls[2][0].cursor).toEqual({
      max_updated_at: "2023-11-14T22:13:20.000Z",
    });
    expect(reports[0].imported_sessions).toBe(3);
  });

  it("splits a batch on the byte budget before the count budget", async () => {
    // 单条会话就可能上百 KB（思考过程 + Deep Research 报告），只按条数分批会撞上
    // 桥接侧 2MiB 请求体上限并吃 413。
    const sessions = Array.from({ length: 4 }, (_, index) => ({
      external_id: `c_${index}`,
      turns: [{ prompt: "x".repeat(400) }],
    }));
    const driver = fakeDriver({
      accounts: [account("alice@x.com")],
      sync: (acc) => ({
        account: acc,
        sessions,
        cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
        listed_sessions: 4,
        changed_sessions: 4,
        skipped_sessions: 0,
        error_code: null,
        error_message: null,
      }),
    });
    const client = fakeClient();
    const runner = createSyncRunner({
      client,
      drivers: [driver],
      batchSize: 20,
      batchBytes: 700,
    });

    await runner.run(config(), null);

    const sizes = client.ingest.mock.calls.map(([request]) => request.sessions.length);
    expect(sizes).toEqual([1, 1, 1, 1]);
    for (const [request] of client.ingest.mock.calls) {
      expect(JSON.stringify(request).length).toBeLessThan(2000);
    }
    // 游标仍然只随最后一批下发。
    expect(client.ingest.mock.calls[0][0].cursor).toBeUndefined();
    expect(client.ingest.mock.calls[3][0].cursor).toEqual({
      max_updated_at: "2023-11-14T22:13:20.000Z",
    });
  });

  it("carries the task id into every ingest call", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.run(config(), {
      task_id: "t1",
      site_ids: ["gemini-web"],
      mode: "incremental",
    });

    expect(client.ingest.mock.calls[0][0].task_id).toBe("t1");
  });

  it("does not ingest when the driver found no sessions", async () => {
    const driver = fakeDriver({
      accounts: [account("alice@x.com")],
      sync: (acc) => ({
        account: acc,
        sessions: [],
        cursor: { max_updated_at: null },
        listed_sessions: 1,
        changed_sessions: 0,
        skipped_sessions: 1,
        error_code: null,
        error_message: null,
      }),
    });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    const reports = await runner.run(config(), null);

    expect(client.ingest).not.toHaveBeenCalled();
    expect(reports[0]).toMatchObject({ synced_accounts: 1, imported_sessions: 0 });
  });
});

describe("sync runner failure reporting", () => {
  it("records a driver error code without aborting other accounts", async () => {
    const driver = fakeDriver({
      accounts: [account("alice@x.com"), account("bob@x.com")],
      sync: (acc) =>
        acc.account_identifier === "alice@x.com"
          ? {
              account: acc,
              sessions: [],
              cursor: null,
              listed_sessions: 0,
              changed_sessions: 0,
              skipped_sessions: 0,
              error_code: "account_slot_unavailable",
              error_message: "drift",
            }
          : {
              account: acc,
              sessions: [{ external_id: "c_bob" }],
              cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
              listed_sessions: 1,
              changed_sessions: 1,
              skipped_sessions: 0,
              error_code: null,
              error_message: null,
            },
    });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    const reports = await runner.run(config(), null);

    expect(reports[0]).toMatchObject({
      discovered_accounts: 2,
      synced_accounts: 1,
      error_code: "account_slot_unavailable",
      error_message: "drift",
    });
  });

  it("reports the task as partial when some accounts failed", async () => {
    const driver = fakeDriver({
      accounts: [account("alice@x.com"), account("bob@x.com")],
      sync: (acc) =>
        acc.account_identifier === "alice@x.com"
          ? {
              account: acc,
              sessions: [],
              cursor: null,
              listed_sessions: 0,
              changed_sessions: 0,
              skipped_sessions: 0,
              error_code: "account_slot_unavailable",
              error_message: "drift",
            }
          : {
              account: acc,
              sessions: [{ external_id: "c_bob" }],
              cursor: { max_updated_at: "2023-11-14T22:13:20.000Z" },
              listed_sessions: 1,
              changed_sessions: 1,
              skipped_sessions: 0,
              error_code: null,
              error_message: null,
            },
    });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.runAndReport(config(), {
      task_id: "t1",
      site_ids: ["gemini-web"],
      mode: "incremental",
    });

    expect(client.reportTaskResult.mock.calls[0][1].status).toBe("partial");
  });

  it("reports the task as failed when every account failed", async () => {
    const driver = fakeDriver({
      accounts: [account("alice@x.com")],
      sync: (acc) => ({
        account: acc,
        sessions: [],
        cursor: null,
        listed_sessions: 0,
        changed_sessions: 0,
        skipped_sessions: 0,
        error_code: "account_slot_unavailable",
        error_message: "drift",
      }),
    });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.runAndReport(config(), {
      task_id: "t1",
      site_ids: ["gemini-web"],
      mode: "incremental",
    });

    expect(client.reportTaskResult.mock.calls[0][1].status).toBe("failed");
  });

  it("reports the task as succeeded when every account synced cleanly", async () => {
    const driver = fakeDriver({ accounts: [account("alice@x.com")] });
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await runner.runAndReport(config(), {
      task_id: "t1",
      site_ids: ["gemini-web"],
      mode: "incremental",
    });

    expect(client.reportTaskResult.mock.calls[0][1].status).toBe("succeeded");
  });

  it("reports task result as failed when execution throws unexpectedly", async () => {
    const driver = fakeDriver({ accounts: [] });
    driver.discoverAccounts = async () => {
      throw new Error("site fetch crashed");
    };
    const client = fakeClient();
    const runner = createSyncRunner({ client, drivers: [driver], batchSize: 10 });

    await expect(
      runner.runAndReport(config(), {
        task_id: "t-boom",
        site_ids: ["gemini-web"],
        mode: "incremental",
      }),
    ).rejects.toThrow("site fetch crashed");

    expect(client.reportTaskResult).toHaveBeenCalledWith("t-boom", {
      status: "failed",
      site_reports: [],
    });
  });
});
