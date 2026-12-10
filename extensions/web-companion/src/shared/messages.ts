/**
 * @file messages.ts — Popup 与后台 service worker 之间的消息契约。
 */

import type { DiscoveredAccountReport } from "@/bridge/protocol";
import type { CompanionSettings, ConnectionState } from "@/bridge/store";

export type PopupRequest =
  | { type: "status" }
  | { type: "pair"; code: string }
  | { type: "unpair" }
  | { type: "sync-now" }
  | { type: "save-settings"; settings: CompanionSettings };

export interface PopupSnapshot {
  connection: ConnectionState;
  paired: boolean;
  settings: CompanionSettings;
  lastSyncAt: string | null;
  lastError: string | null;
  discoveredAccounts: DiscoveredAccountReport[];
}

export interface PopupReply {
  ok: boolean;
  message: string | null;
  snapshot: PopupSnapshot;
}
