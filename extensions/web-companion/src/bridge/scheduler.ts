/**
 * @file scheduler.ts — 抗 MV3 休眠的双触发调度（`chrome.alarms` 周期 + `wait` 长轮询 + 指数退避）。
 *
 * 桌面端未启动时静默指数退避重连，零报错弹窗（扩展不申请 `notifications` 权限）。
 */

import { BridgeError, type BridgeClient } from "@/bridge/client";
import type { DiscoveredAccountReport, PollRequest, SyncConfig } from "@/bridge/protocol";
import type { SyncRunner } from "@/bridge/sync-runner";
import type { AlarmCreateInfo, AlarmsApi } from "@/shared/browser";

export const PERIODIC_ALARM_NAME = "assetiweave-web-companion-periodic";
export const DEFAULT_INTERVAL_MINUTES = 30;
const BASE_BACKOFF_MS = 2000;
const MAX_BACKOFF_MS = 300000;

export type ConnectionPatch = {
  connection?: "online" | "offline" | "unpaired";
  lastSyncAt?: string;
  lastError?: string | null;
};

export interface SchedulerOptions {
  client: BridgeClient;
  runner: SyncRunner;
  alarms: AlarmsApi;
  intervalMinutes?: number;
  sleep?: (ms: number) => Promise<void>;
  signal?: AbortSignal;
  /** 缓存的已发现账号，随每次 poll 上报给桌面端自动建号。 */
  getDiscoveredAccounts?: () => DiscoveredAccountReport[];
  /** 外部（如 Popup「立即同步」）正在执行的任务 ID 列表。 */
  getInflightTaskIds?: () => string[];
  /** 长轮询 / 后台周期同步期间同步更新扩展状态快照。 */
  onStatus?: (patch: ConnectionPatch) => void | Promise<void>;
}

export interface Scheduler {
  start(): void;
  runPollLoop(): Promise<void>;
  handleAlarm(): Promise<void>;
}

export function nextBackoffDelayMs(attempt: number): number {
  const exponent = Math.max(0, attempt - 1);
  return Math.min(MAX_BACKOFF_MS, BASE_BACKOFF_MS * 2 ** exponent);
}

function defaultSleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function buildPollRequest(
  mode: "wait" | "immediate",
  supportedSites: string[],
  discoveredAccounts: DiscoveredAccountReport[] = [],
  inflightTaskIds: string[] = [],
): PollRequest {
  return {
    poll_mode: mode,
    supported_sites: supportedSites,
    inflight_task_ids: inflightTaskIds,
    ...(discoveredAccounts.length > 0 ? { discovered_accounts: discoveredAccounts } : {}),
  };
}

export function createScheduler(options: SchedulerOptions): Scheduler {
  const sleep = options.sleep ?? defaultSleep;
  const intervalMinutes = options.intervalMinutes ?? DEFAULT_INTERVAL_MINUTES;
  const activeTaskIds = new Set<string>();

  function pollRequest(mode: "wait" | "immediate"): PollRequest {
    const discovered = options.getDiscoveredAccounts?.() ?? [];
    const inflight = Array.from(
      new Set([...activeTaskIds, ...(options.getInflightTaskIds?.() ?? [])]),
    );
    return buildPollRequest(mode, options.runner.supportedSites(), discovered, inflight);
  }

  async function notifyStatus(patch: ConnectionPatch): Promise<void> {
    await options.onStatus?.(patch);
  }

  async function handleAlarm(): Promise<void> {
    try {
      const response = await options.client.poll(pollRequest("immediate"));
      if (!response) {
        await notifyStatus({ connection: "online", lastError: null });
        return;
      }
      await options.runner.run(response.sync_config, null);
      await notifyStatus({
        connection: "online",
        lastSyncAt: new Date().toISOString(),
        lastError: null,
      });
    } catch (error) {
      await notifyStatus({
        connection: error instanceof BridgeError && error.code === "not_paired" ? "unpaired" : "offline",
        lastError: error instanceof BridgeError ? error.message : null,
      });
    }
  }

  async function runPollLoop(): Promise<void> {
    let attempt = 0;
    while (!options.signal?.aborted) {
      let delay = nextBackoffDelayMs(1);
      try {
        const response = await options.client.poll(pollRequest("wait"));
        attempt = 0;
        if (response) {
          const taskId = response.task?.task_id ?? null;
          if (taskId) activeTaskIds.add(taskId);
          try {
            const reports = await options.runner.runAndReport(response.sync_config, response.task);
            const didWork = Boolean(response.task) || reports.some((r) => r.synced_accounts > 0);
            await notifyStatus({
              connection: "online",
              lastError: null,
              ...(didWork ? { lastSyncAt: new Date().toISOString() } : {}),
            });
          } finally {
            if (taskId) activeTaskIds.delete(taskId);
          }
        } else {
          await notifyStatus({ connection: "online", lastError: null });
        }
      } catch (error) {
        if (error instanceof BridgeError && error.code === "not_paired") {
          await notifyStatus({ connection: "unpaired", lastError: null });
          return;
        }
        const isBridgeDown =
          error instanceof BridgeError &&
          (error.code === "bridge_offline" || error.code === "bridge_timeout");
        await notifyStatus({
          ...(isBridgeDown ? { connection: "offline" as const } : { connection: "online" as const }),
          lastError: error instanceof BridgeError ? error.message : String(error),
        });
        attempt += 1;
        delay = nextBackoffDelayMs(attempt);
      }
      if (options.signal?.aborted) return;
      await sleep(delay);
    }
  }

  return {
    start() {
      if (intervalMinutes > 0) {
        const info: AlarmCreateInfo = { periodInMinutes: intervalMinutes };
        options.alarms.create(PERIODIC_ALARM_NAME, info);
      } else {
        void options.alarms.clear(PERIODIC_ALARM_NAME);
      }
    },
    runPollLoop,
    handleAlarm,
  };
}

export type { SyncConfig };
