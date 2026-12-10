/**
 * @file browser.ts — 扩展用到的最小 `chrome.*` API 类型与取用入口。
 *
 * 仓库不引入 `@types/chrome`，此处只声明实际使用的最小表面，
 * 且全部通过依赖注入进入业务模块，便于 Vitest 注入模拟桩。
 */

export interface AlarmCreateInfo {
  delayInMinutes?: number;
  periodInMinutes?: number;
  when?: number;
}

export interface AlarmsApi {
  create(name: string, info: AlarmCreateInfo): void;
  clear(name: string): Promise<boolean>;
  onAlarm: { addListener(listener: (alarm: { name: string }) => void): void };
}

export interface StorageArea {
  get(keys: string | string[] | null): Promise<Record<string, unknown>>;
  set(items: Record<string, unknown>): Promise<void>;
  remove(keys: string | string[]): Promise<void>;
}

export interface RuntimeApi {
  getManifest(): { version: string };
  sendMessage(message: unknown): Promise<unknown>;
  onMessage: {
    addListener(
      listener: (
        message: unknown,
        sender: unknown,
        sendResponse: (response: unknown) => void,
      ) => boolean | void,
    ): void;
  };
}

export interface TabInfo {
  id?: number;
  url?: string;
}

export interface TabsApi {
  query(query: { url?: string[] }): Promise<TabInfo[]>;
}

export interface BrowserApi {
  alarms: AlarmsApi;
  storage: { local: StorageArea };
  runtime: RuntimeApi;
  tabs: TabsApi;
}

export function getBrowser(): BrowserApi {
  const candidate = (globalThis as { chrome?: BrowserApi }).chrome;
  if (!candidate) {
    throw new Error("AssetIWeave Web Companion must run inside a WebExtension runtime");
  }
  return candidate;
}
