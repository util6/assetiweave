/**
 * @file controller.ts — 后台 service worker 编排（配对、状态、调度、Popup 消息）。
 *
 * 调度生命周期由本模块统一持有：端口或周期变更、首次配对、解绑都会**重建**调度器，
 * 而不是让 `bootstrap()` 时创建的调度器一直用旧端口/旧周期跑下去。
 */

import { createBridgeClient, BridgeError, type BridgeClient } from "@/bridge/client";
import { createScheduler, PERIODIC_ALARM_NAME, type Scheduler } from "@/bridge/scheduler";
import {
  createCompanionStore,
  DEFAULT_SETTINGS,
  type CompanionSettings,
  type CompanionStore,
  type CompanionStatus,
} from "@/bridge/store";
import { createSyncRunner, type SyncRunner } from "@/bridge/sync-runner";
import { createBackgroundExecutor } from "@/drivers/executor";
import { createGeminiWebDriver } from "@/drivers/gemini-web/driver";
import { createPersistentSkipCache } from "@/drivers/gemini-web/skip-cache";
import type { SiteDriver } from "@/drivers/types";
import type { BrowserApi } from "@/shared/browser";
import type { DiscoveredAccountReport } from "@/bridge/protocol";
import type { PopupReply, PopupRequest, PopupSnapshot } from "@/shared/messages";

export interface ControllerOptions {
  browser: BrowserApi;
  fetchImpl: typeof fetch;
  browserName?: string;
}

export interface Controller {
  bootstrap(): Promise<void>;
  handleMessage(request: PopupRequest): Promise<PopupReply>;
  /** 停止后台调度（测试与显式收尾用）。 */
  dispose(): void;
}

export function createController(options: ControllerOptions): Controller {
  const store: CompanionStore = createCompanionStore(options.browser.storage.local);
  let token: string | null = null;
  let discoveredAccounts: DiscoveredAccountReport[] = [];
  let port = DEFAULT_SETTINGS.port;
  let scheduler: Scheduler | null = null;
  let pollAbort: AbortController | null = null;
  // 站点拉取串行链：`chrome.alarms` 周期任务、长轮询下发的桌面端任务、Popup「立即同步」
  // 三路都可能同时触发同一站点驱动；不加互斥会并发跑两遍 discover + 详情拉取。
  let syncChain: Promise<unknown> = Promise.resolve();
  const inflightTaskIds = new Set<string>();

  function clientFor(currentPort: number): BridgeClient {
    return createBridgeClient({
      fetchImpl: options.fetchImpl,
      port: currentPort,
      extensionVersion: options.browser.runtime.getManifest().version,
      browser: options.browserName ?? "chrome",
      getToken: () => token,
    });
  }

  function serialize<T>(job: () => Promise<T>): Promise<T> {
    const run = syncChain.then(job, job);
    syncChain = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }

  function drivers(): SiteDriver[] {
    const executor = createBackgroundExecutor({ fetchImpl: options.fetchImpl });
    const skipCache = createPersistentSkipCache({
      get: async (key) => (await options.browser.storage.local.get(key))[key],
      set: (key, value) => options.browser.storage.local.set({ [key]: value }),
    });
    return [createGeminiWebDriver({ executor, skipCache })];
  }

  /** 每次按当前端口新建 runner，并把所有站点拉取排进同一条串行链。 */
  function runner(): SyncRunner {
    const base = createSyncRunner({ client: clientFor(port), drivers: drivers(), batchSize: 20 });
    return {
      supportedSites: () => base.supportedSites(),
      discoverAccounts: () => serialize(() => base.discoverAccounts()),
      run: (config, task) => serialize(() => base.run(config, task)),
      runAndReport: async (config, task) => {
        if (task) inflightTaskIds.add(task.task_id);
        try {
          return await serialize(() => base.runAndReport(config, task));
        } finally {
          if (task) inflightTaskIds.delete(task.task_id);
        }
      },
    };
  }

  async function snapshot(): Promise<PopupSnapshot> {
    const [pairing, settings, status] = await Promise.all([
      store.loadPairing(),
      store.loadSettings(),
      store.loadStatus(),
    ]);
    return {
      connection: pairing ? status.connection : "unpaired",
      paired: Boolean(pairing),
      settings,
      lastSyncAt: status.lastSyncAt,
      lastError: status.lastError,
      discoveredAccounts: status.discoveredAccounts,
    };
  }

  async function saveStatus(patch: Partial<CompanionStatus>): Promise<void> {
    const current = await store.loadStatus();
    await store.saveStatus({ ...current, ...patch });
  }

  function stopScheduler(): void {
    pollAbort?.abort();
    pollAbort = null;
    scheduler = null;
  }

  /** 按当前端口与周期重建调度器；已配对时才维持长轮询。 */
  function startScheduler(settings: CompanionSettings, paired: boolean): void {
    stopScheduler();
    const abort = new AbortController();
    pollAbort = abort;
    const created = createScheduler({
      client: clientFor(settings.port),
      runner: runner(),
      alarms: options.browser.alarms,
      intervalMinutes: settings.intervalMinutes,
      getDiscoveredAccounts: () => discoveredAccounts,
      getInflightTaskIds: () => [...inflightTaskIds],
      signal: abort.signal,
    });
    scheduler = created;
    created.start();
    if (paired) void created.runPollLoop();
  }

  async function refreshDiscoveredAccounts(): Promise<void> {
    try {
      const accounts = await runner().discoverAccounts();
      discoveredAccounts = accounts;
      await saveStatus({ discoveredAccounts: accounts });
    } catch {
      // 站点不可达时保留上一次发现结果。
    }
  }

  async function bootstrap(): Promise<void> {
    const pairing = await store.loadPairing();
    token = pairing?.token ?? null;
    discoveredAccounts = (await store.loadStatus()).discoveredAccounts;
    const settings = await store.loadSettings();
    port = settings.port;

    options.browser.alarms.onAlarm.addListener((alarm) => {
      if (alarm.name === PERIODIC_ALARM_NAME && token) void scheduler?.handleAlarm();
    });

    startScheduler(settings, Boolean(pairing));

    if (pairing) {
      const client = clientFor(settings.port);
      try {
        const hello = await client.hello();
        await saveStatus({
          connection: hello.paired ? "online" : "offline",
          lastError: null,
        });
      } catch (error) {
        await saveStatus({
          connection: "offline",
          lastError: error instanceof BridgeError ? error.message : "bridge unreachable",
        });
      }
      await refreshDiscoveredAccounts();
    }
  }

  async function handleMessage(request: PopupRequest): Promise<PopupReply> {
    const settings = await store.loadSettings();
    port = settings.port;
    const client = clientFor(settings.port);
    let message: string | null = null;

    try {
      if (request.type === "pair") {
        const paired = await client.pair(request.code);
        token = paired.token;
        await store.savePairing({
          token: paired.token,
          instance_id: paired.instance_id,
          server_id: paired.server_id,
        });
        await saveStatus({ connection: "online", lastError: null });
        await refreshDiscoveredAccounts();
        // 首次配对后立刻起长轮询；否则要等 MV3 service worker 下次重启才响应「立即同步」。
        startScheduler(settings, true);
      } else if (request.type === "unpair") {
        stopScheduler();
        await options.browser.alarms.clear(PERIODIC_ALARM_NAME);
        token = null;
        discoveredAccounts = [];
        await store.clearPairing();
        await saveStatus({ connection: "unpaired", lastError: null, discoveredAccounts: [] });
      } else if (request.type === "save-settings") {
        await store.saveSettings(request.settings);
        port = request.settings.port;
        // 端口/周期变更必须重建调度器：旧调度器持有的是旧端口的 client，
        // 长轮询会一直打旧端口直到 service worker 被回收。
        startScheduler(request.settings, Boolean(token));
      } else if (request.type === "sync-now") {
        await refreshDiscoveredAccounts();
        const response = await client.poll({
          poll_mode: "immediate",
          supported_sites: runner().supportedSites(),
          inflight_task_ids: [...inflightTaskIds],
          ...(discoveredAccounts.length > 0 ? { discovered_accounts: discoveredAccounts } : {}),
        });
        if (response) {
          await runner().runAndReport(response.sync_config, response.task);
          await saveStatus({
            connection: "online",
            lastSyncAt: new Date().toISOString(),
            lastError: null,
          });
        }
      }
    } catch (error) {
      message = error instanceof BridgeError ? `${error.code}: ${error.message}` : String(error);
      await saveStatus({ lastError: message });
    }

    return { ok: message === null, message, snapshot: await snapshot() };
  }

  return {
    bootstrap,
    handleMessage,
    dispose: stopScheduler,
  };
}
