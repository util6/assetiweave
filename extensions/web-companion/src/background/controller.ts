/**
 * @file controller.ts — 后台 service worker 编排（配对、状态、调度、Popup 消息）。
 */

import { createBridgeClient, BridgeError, type BridgeClient } from "@/bridge/client";
import { createScheduler, PERIODIC_ALARM_NAME, type Scheduler } from "@/bridge/scheduler";
import { createCompanionStore, type CompanionStore, type CompanionStatus } from "@/bridge/store";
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
}

export function createController(options: ControllerOptions): Controller {
  const store: CompanionStore = createCompanionStore(options.browser.storage.local);
  let token: string | null = null;
  let discoveredAccounts: DiscoveredAccountReport[] = [];

  function clientFor(port: number): BridgeClient {
    return createBridgeClient({
      fetchImpl: options.fetchImpl,
      port,
      extensionVersion: options.browser.runtime.getManifest().version,
      browser: options.browserName ?? "chrome",
      getToken: () => token,
    });
  }

  function drivers(): SiteDriver[] {
    const executor = createBackgroundExecutor({ fetchImpl: options.fetchImpl });
    const skipCache = createPersistentSkipCache({
      get: async (key) => (await options.browser.storage.local.get(key))[key],
      set: (key, value) => options.browser.storage.local.set({ [key]: value }),
    });
    return [createGeminiWebDriver({ executor, skipCache })];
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

  function buildRunner(client: BridgeClient): SyncRunner {
    return createSyncRunner({ client, drivers: drivers(), batchSize: 20 });
  }

  async function refreshDiscoveredAccounts(client: BridgeClient): Promise<void> {
    try {
      const accounts = await buildRunner(client).discoverAccounts();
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
    const client = clientFor(settings.port);

    const scheduler: Scheduler = createScheduler({
      client,
      runner: buildRunner(client),
      alarms: options.browser.alarms,
      intervalMinutes: settings.intervalMinutes,
      getDiscoveredAccounts: () => discoveredAccounts,
    });
    scheduler.start();
    options.browser.alarms.onAlarm.addListener((alarm) => {
      if (alarm.name === PERIODIC_ALARM_NAME) void scheduler.handleAlarm();
    });

    if (pairing) {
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
      await refreshDiscoveredAccounts(client);
      void scheduler.runPollLoop();
    }
  }

  async function handleMessage(request: PopupRequest): Promise<PopupReply> {
    const settings = await store.loadSettings();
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
        await refreshDiscoveredAccounts(client);
      } else if (request.type === "unpair") {
        token = null;
        discoveredAccounts = [];
        await store.clearPairing();
        await saveStatus({ connection: "unpaired", lastError: null, discoveredAccounts: [] });
      } else if (request.type === "save-settings") {
        await store.saveSettings(request.settings);
      } else if (request.type === "sync-now") {
        const response = await client.poll({
          poll_mode: "immediate",
          supported_sites: buildRunner(client).supportedSites(),
          inflight_task_ids: [],
        });
        if (response) {
          await buildRunner(client).runAndReport(response.sync_config, response.task);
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

  return { bootstrap, handleMessage };
}
