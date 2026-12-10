/**
 * @file protocol.ts — 与本地桥接服务（#410）锁定的跨端 HTTP 线级协议契约。
 *
 * 字段逐字对齐工单 #411 / #410 的 TypeScript 定义，扩展侧不得增删字段。
 */

export const PROTOCOL_VERSION = 1 as const;
export const CLIENT_ID = "web-companion" as const;
export const DEFAULT_BRIDGE_PORT = 47329;

export type BridgeEnvelope<T> =
  | { ok: true; data: T }
  | { ok: false; error: { code: string; message: string } };

// 1) POST /v1/hello
export interface HelloRequest {
  client: typeof CLIENT_ID;
  extension_version: string;
  protocol_version: typeof PROTOCOL_VERSION;
}
export interface HelloResponse {
  server_id: string;
  server_version: string;
  protocol_version: typeof PROTOCOL_VERSION;
  paired: boolean;
}

// 2) POST /v1/pair
export interface PairRequest {
  code: string;
  browser: string;
  profile_label?: string;
  extension_version: string;
}
export interface PairResponse {
  instance_id: string;
  token: string;
  server_id: string;
}

// 3) POST /v1/ext/poll
export interface DiscoveredAccountReport {
  site_id: string;
  account_identifier: string;
  display_name?: string | null;
  avatar_url?: string | null;
}

export interface PollRequest {
  poll_mode?: "wait" | "immediate";
  supported_sites: string[];
  inflight_task_ids: string[];
  discovered_accounts?: DiscoveredAccountReport[];
}

export interface DisabledAccount {
  site_id: string;
  account_identifier: string;
}

export interface AccountCursorEntry {
  site_id: string;
  account_identifier: string;
  cursor: Record<string, unknown> | null;
}

export interface SyncConfig {
  enabled_sites: string[];
  disabled_accounts: DisabledAccount[];
  cursors: AccountCursorEntry[];
}

export interface BridgeTask {
  task_id: string;
  site_ids: string[];
  account_identifiers?: string[];
  mode: "incremental" | "full";
}

export interface PollResponse {
  sync_config: SyncConfig;
  task: BridgeTask | null;
}

// 4) POST /v1/ext/ingest
export interface IngestAccount {
  account_identifier: string;
  display_name?: string | null;
  avatar_url?: string | null;
}

export interface IngestRequest {
  task_id?: string | null;
  site_id: string;
  account: IngestAccount;
  sessions: unknown[];
  cursor?: { max_updated_at?: string | null; [key: string]: unknown } | null;
}

export interface IngestResponse {
  account_id: string;
  imported_sessions: number;
  changed_sessions: number;
  skipped_sessions: number;
}

// 5) POST /v1/ext/tasks/{task_id}/result
export interface SiteReport {
  site_id: string;
  discovered_accounts: number;
  synced_accounts: number;
  imported_sessions: number;
  error_code?: string | null;
  error_message?: string | null;
}

export interface TaskResultRequest {
  status: "succeeded" | "partial" | "failed";
  site_reports: SiteReport[];
}

export interface TaskResultResponse {
  settled: true;
}
