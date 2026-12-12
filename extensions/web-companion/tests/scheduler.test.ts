import { describe, expect, it, vi } from "vitest";
import { createScheduler, nextBackoffDelayMs } from "@/bridge/scheduler";
import { BridgeError } from "@/bridge/client";
import type { PollRequest, PollResponse, SyncConfig } from "@/bridge/protocol";
import type { AlarmCreateInfo } from "@/shared/browser";

const EMPTY_CONFIG: SyncConfig = { enabled_sites: ["gemini-web"], disabled_accounts: [], cursors: [] };

function fakeClient(poll: (request: PollRequest) => Promise<PollResponse | null>) {
  return {
    baseUrl: () => "http://127.0.0.1:47329",
    hello: vi.fn(async (): Promise<never> => {
      throw new Error("unused");
    }),
    pair: vi.fn(async (_code: string): Promise<never> => {
      throw new Error("unused");
    }),
    poll: vi.fn(poll),
    ingest: vi.fn(async () => ({
      account_id: "a1",
      imported_sessions: 0,
      changed_sessions: 0,
      skipped_sessions: 0,
    })),
    reportTaskResult: vi.fn(async () => ({ settled: true as const })),
  };
}

function fakeRunner() {
  return {
    supportedSites: () => ["gemini-web"],
    discoverAccounts: vi.fn(async () => []),
    run: vi.fn(async () => []),
    runAndReport: vi.fn(async () => []),
  };
}

function fakeAlarms() {
  const created: Array<{ name: string; info: AlarmCreateInfo }> = [];
  return {
    created,
    create(name: string, info: AlarmCreateInfo) {
      created.push({ name, info });
    },
    clear: vi.fn(async () => true),
    onAlarm: { addListener: vi.fn() },
  };
}

function harness(options: {
  poll: (request: PollRequest) => Promise<PollResponse | null>;
  maxIterations?: number;
}) {
  const client = fakeClient(options.poll);
  const runner = fakeRunner();
  const alarms = fakeAlarms();
  const delays: number[] = [];
  const controller = new AbortController();
  let iterations = 0;

  const scheduler = createScheduler({
    client,
    runner,
    alarms,
    intervalMinutes: 30,
    sleep: async (ms) => {
      delays.push(ms);
      iterations += 1;
      if (iterations >= (options.maxIterations ?? 1)) controller.abort();
    },
    signal: controller.signal,
  });

  return { scheduler, client, runner, alarms, delays };
}

describe("nextBackoffDelayMs", () => {
  it("grows exponentially from two seconds and caps at five minutes", () => {
    expect([1, 2, 3, 4, 20].map((attempt) => nextBackoffDelayMs(attempt))).toEqual([
      2000, 4000, 8000, 16000, 300000,
    ]);
  });
});

describe("scheduler long polling", () => {
  it("backs off silently while the desktop is offline", async () => {
    const { scheduler, delays } = harness({
      poll: async () => {
        throw new BridgeError("bridge_offline", "offline");
      },
      maxIterations: 4,
    });

    await expect(scheduler.runPollLoop()).resolves.toBeUndefined();
    expect(delays).toEqual([2000, 4000, 8000, 16000]);
  });

  it("resets the backoff after a successful poll", async () => {
    let calls = 0;
    const { scheduler, delays } = harness({
      poll: async () => {
        calls += 1;
        if (calls === 1) throw new BridgeError("bridge_offline", "offline");
        if (calls === 2) throw new BridgeError("bridge_offline", "offline");
        return { sync_config: EMPTY_CONFIG, task: null };
      },
      maxIterations: 3,
    });

    await scheduler.runPollLoop();

    expect(delays).toEqual([2000, 4000, 2000]);
  });

  it("consumes a desktop task and reports the terminal result", async () => {
    const { scheduler, runner, client } = harness({
      poll: async (request) =>
        request.poll_mode === "wait"
          ? {
              sync_config: EMPTY_CONFIG,
              task: { task_id: "t1", site_ids: ["gemini-web"], mode: "incremental" },
            }
          : null,
      maxIterations: 1,
    });

    await scheduler.runPollLoop();

    expect(runner.runAndReport).toHaveBeenCalledWith(EMPTY_CONFIG, {
      task_id: "t1",
      site_ids: ["gemini-web"],
      mode: "incremental",
    });
    expect(client.poll.mock.calls[0][0].poll_mode).toBe("wait");
    expect(client.poll.mock.calls[0][0].supported_sites).toEqual(["gemini-web"]);
  });

  it("sends inflight task ids while a task is running", async () => {
    const controller = new AbortController();
    let releaseTask!: () => void;
    const taskGate = new Promise<void>((resolve) => {
      releaseTask = resolve;
    });
    let waitCalls = 0;
    const client = fakeClient(async (request) => {
      if (request.poll_mode === "wait") {
        waitCalls += 1;
        if (waitCalls === 1) {
          return {
            sync_config: EMPTY_CONFIG,
            task: { task_id: "t-inflight", site_ids: ["gemini-web"], mode: "incremental" },
          };
        }
      }
      return null;
    });
    const runner = fakeRunner();
    runner.runAndReport = vi.fn(async () => {
      await taskGate;
      return [];
    });
    const scheduler = createScheduler({
      client,
      runner,
      alarms: fakeAlarms(),
      intervalMinutes: 30,
      sleep: async () => controller.abort(),
      signal: controller.signal,
    });

    const loop = scheduler.runPollLoop();
    await vi.waitFor(() => expect(runner.runAndReport).toHaveBeenCalledTimes(1));
    await scheduler.handleAlarm();
    releaseTask();
    await loop;

    const alarmCall = client.poll.mock.calls.find(([req]) => req.poll_mode === "immediate");
    expect(alarmCall?.[0].inflight_task_ids).toEqual(["t-inflight"]);
  });

  it("reports cached discovered accounts with every poll", async () => {
    const client = fakeClient(async () => null);
    const alarms = fakeAlarms();
    const controller = new AbortController();
    const scheduler = createScheduler({
      client,
      runner: fakeRunner(),
      alarms,
      intervalMinutes: 30,
      getDiscoveredAccounts: () => [
        { site_id: "gemini-web", account_identifier: "alice@x.com", display_name: "Alice" },
      ],
      sleep: async () => controller.abort(),
      signal: controller.signal,
    });

    await scheduler.runPollLoop();

    expect(client.poll.mock.calls[0][0].discovered_accounts).toEqual([
      { site_id: "gemini-web", account_identifier: "alice@x.com", display_name: "Alice" },
    ]);
  });

  it("stops polling when the extension is not paired", async () => {
    const { scheduler, delays } = harness({
      poll: async () => {
        throw new BridgeError("not_paired", "not paired");
      },
      maxIterations: 1,
    });

    await scheduler.runPollLoop();

    expect(delays).toEqual([]);
  });
});

describe("scheduler alarm trigger", () => {
  it("pulls sync_config immediately and syncs silently without a task", async () => {
    const { scheduler, client, runner } = harness({
      poll: async () => ({ sync_config: EMPTY_CONFIG, task: null }),
    });

    await scheduler.handleAlarm();

    expect(client.poll.mock.calls[0][0].poll_mode).toBe("immediate");
    expect(runner.run).toHaveBeenCalledWith(EMPTY_CONFIG, null);
    expect(runner.runAndReport).not.toHaveBeenCalled();
  });

  it("registers a 30 minute alarm by default", () => {
    const { scheduler, alarms } = harness({ poll: async () => null });

    scheduler.start();

    expect(alarms.created).toEqual([
      { name: "assetiweave-web-companion-periodic", info: { periodInMinutes: 30 } },
    ]);
  });

  it("clears the alarm when periodic sync is disabled", () => {
    const client = fakeClient(async () => null);
    const alarms = fakeAlarms();
    const scheduler = createScheduler({
      client,
      runner: fakeRunner(),
      alarms,
      intervalMinutes: 0,
      sleep: async () => {},
    });

    scheduler.start();

    expect(alarms.created).toEqual([]);
    expect(alarms.clear).toHaveBeenCalledWith("assetiweave-web-companion-periodic");
  });

  it("swallows bridge failures during an alarm run", async () => {
    const { scheduler } = harness({
      poll: async () => {
        throw new BridgeError("bridge_offline", "offline");
      },
    });

    await expect(scheduler.handleAlarm()).resolves.toBeUndefined();
  });

  it("updates connection status and lastSyncAt during poll loop and alarm", async () => {
    const updates: Array<Record<string, unknown>> = [];
    const controller = new AbortController();
    const client = fakeClient(async () => ({
      sync_config: EMPTY_CONFIG,
      task: { task_id: "t1", site_ids: ["gemini-web"], mode: "incremental" },
    }));
    const scheduler = createScheduler({
      client,
      runner: fakeRunner(),
      alarms: fakeAlarms(),
      onStatus: (patch) => {
        updates.push(patch);
      },
      sleep: async () => controller.abort(),
      signal: controller.signal,
    });

    await scheduler.runPollLoop();
    await scheduler.handleAlarm();

    expect(updates.length).toBeGreaterThanOrEqual(2);
    expect(updates[0]).toMatchObject({ connection: "online", lastError: null });
    expect(typeof updates[0].lastSyncAt).toBe("string");
    expect(updates[1]).toMatchObject({ connection: "online", lastError: null });
    expect(typeof updates[1].lastSyncAt).toBe("string");
  });
});
