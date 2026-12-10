/**
 * @file store.ts — 伴侣扩展本地状态（配对令牌、端口、周期、已发现账号、最近同步时间）。
 *
 * 全部落在 `chrome.storage.local`；令牌只存本机扩展沙箱内，不写任何磁盘明文。
 */

import { DEFAULT_BRIDGE_PORT } from "@/bridge/protocol";
import { DEFAULT_INTERVAL_MINUTES } from "@/bridge/scheduler";
import type { DiscoveredAccountReport } from "@/bridge/protocol";
import type { StorageArea } from "@/shared/browser";

const PAIRING_KEY = "bridge.pairing";
const SETTINGS_KEY = "bridge.settings";
const STATUS_KEY = "bridge.status";

export interface PairingState {
  token: string;
  instance_id: string;
  server_id: string;
}

export interface CompanionSettings {
  port: number;
  intervalMinutes: number;
}

export type ConnectionState = "unpaired" | "offline" | "online";

export interface CompanionStatus {
  connection: ConnectionState;
  lastSyncAt: string | null;
  lastError: string | null;
  discoveredAccounts: DiscoveredAccountReport[];
}

export interface CompanionStore {
  loadPairing(): Promise<PairingState | null>;
  savePairing(state: PairingState): Promise<void>;
  clearPairing(): Promise<void>;
  loadSettings(): Promise<CompanionSettings>;
  saveSettings(settings: CompanionSettings): Promise<void>;
  loadStatus(): Promise<CompanionStatus>;
  saveStatus(status: CompanionStatus): Promise<void>;
}

export const DEFAULT_SETTINGS: CompanionSettings = {
  port: DEFAULT_BRIDGE_PORT,
  intervalMinutes: DEFAULT_INTERVAL_MINUTES,
};

export const DEFAULT_STATUS: CompanionStatus = {
  connection: "unpaired",
  lastSyncAt: null,
  lastError: null,
  discoveredAccounts: [],
};

function isPairingState(value: unknown): value is PairingState {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.token === "string" &&
    typeof candidate.instance_id === "string" &&
    typeof candidate.server_id === "string"
  );
}

export function createCompanionStore(storage: StorageArea): CompanionStore {
  return {
    async loadPairing() {
      const raw = await storage.get(PAIRING_KEY);
      const value = raw[PAIRING_KEY];
      return isPairingState(value) ? value : null;
    },
    async savePairing(state) {
      await storage.set({ [PAIRING_KEY]: state });
    },
    async clearPairing() {
      await storage.remove(PAIRING_KEY);
    },
    async loadSettings() {
      const raw = await storage.get(SETTINGS_KEY);
      const value = raw[SETTINGS_KEY] as Partial<CompanionSettings> | undefined;
      return {
        port: typeof value?.port === "number" ? value.port : DEFAULT_SETTINGS.port,
        intervalMinutes:
          typeof value?.intervalMinutes === "number"
            ? value.intervalMinutes
            : DEFAULT_SETTINGS.intervalMinutes,
      };
    },
    async saveSettings(settings) {
      await storage.set({ [SETTINGS_KEY]: settings });
    },
    async loadStatus() {
      const raw = await storage.get(STATUS_KEY);
      const value = raw[STATUS_KEY] as Partial<CompanionStatus> | undefined;
      return {
        connection: value?.connection ?? DEFAULT_STATUS.connection,
        lastSyncAt: value?.lastSyncAt ?? null,
        lastError: value?.lastError ?? null,
        discoveredAccounts: Array.isArray(value?.discoveredAccounts)
          ? (value.discoveredAccounts as DiscoveredAccountReport[])
          : [],
      };
    },
    async saveStatus(status) {
      await storage.set({ [STATUS_KEY]: status });
    },
  };
}
