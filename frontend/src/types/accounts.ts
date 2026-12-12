import type { ConversationSyncMode } from "../services/conversations";

export type AccountDomain = "web" | "acp";

export type AccountAuthType =
  | "companion_bridge"
  | "browser_profile"
  | "cookie_jar"
  | "oauth_token"
  | "api_key"
  | "config_directory"
  | "none";

export type AccountStatus =
  | "active"
  | "expiring"
  | "needs_reauth"
  | "disabled"
  | "error";

export interface Account {
  id: string;
  domain: AccountDomain;
  provider: string;
  auth_type: AccountAuthType;
  display_name: string;
  account_identifier?: string | null;
  avatar_url?: string | null;
  status: AccountStatus;
  last_verified_at?: string | null;
  expires_at?: string | null;
  last_error_code?: string | null;
  last_error_message?: string | null;
  metadata_json?: string | null;
  created_at: string;
  updated_at: string;
}

export interface WebSyncAccountConfig {
  account_id: string;
  site_id: string;
  source_id: string;
  last_synced_at?: string | null;
}

export interface AccountView {
  account: Account;
  web_sync?: WebSyncAccountConfig | null;
  /** 该账号来源已导入的网页会话数；后端只读统计，未关联来源时缺省。 */
  synced_session_count?: number | null;
}

export interface AccountDeleteResult {
  account_id: string;
  purged_history: boolean;
  removed_credentials: boolean;
  removed_profile_directory: boolean;
}

export interface AccountVerifyResult {
  account_id: string;
  status: AccountStatus;
  verified: boolean;
  error_code?: string | null;
  message?: string | null;
}

export interface AccountListParams {
  domain?: AccountDomain | null;
  provider?: string | null;
  site_id?: string | null;
  status?: AccountStatus | null;
}

export interface WebAccountCreateParams {
  site_id: string;
  source_id?: string | null;
  source_name?: string | null;
  source_location?: string | null;
}

export interface AccountCreateParams {
  domain: AccountDomain;
  provider: string;
  auth_type: AccountAuthType;
  display_name: string;
  account_identifier?: string | null;
  avatar_url?: string | null;
  metadata_json?: string | null;
  web?: WebAccountCreateParams | null;
}

export interface AccountUpdateParams {
  account_id: string;
  display_name?: string | null;
  account_identifier?: string | null;
  avatar_url?: string | null;
  metadata_json?: string | null;
}

export interface AccountSetEnabledParams {
  account_id: string;
  enabled: boolean;
}

export interface AccountVerifyParams {
  account_id: string;
}

export interface AccountDeleteParams {
  account_id: string;
  purge_history?: boolean;
}

export interface WebBridgeStatusView {
  server_id: string;
  running: boolean;
  port: number;
  diagnostic?: string | null;
  extension_dir?: string | null;
  paired_instance_count: number;
  online_instance_count: number;
  pairing_code_pending: boolean;
}

export interface WebBridgePairingCodeView {
  code: string;
  expires_in_seconds: number;
}

export interface WebCompanionInstanceView {
  instance_id: string;
  browser: string;
  profile_label?: string | null;
  extension_version: string;
  paired_at: string;
  last_seen_at: string;
  online: boolean;
}

export interface WebCompanionSyncParams {
  site_ids?: string[];
  account_identifiers?: string[] | null;
  mode?: ConversationSyncMode | null;
}

export interface WebCompanionSiteReport {
  site_id: string;
  discovered_accounts: number;
  synced_accounts: number;
  imported_sessions: number;
  error_code?: string | null;
  error_message?: string | null;
}

export type WebCompanionSyncOutcome =
  | "dispatched"
  | "companion_offline"
  | "no_enabled_sites"
  | "settlement_timeout"
  | (string & {});

export interface WebCompanionSyncResult {
  outcome: WebCompanionSyncOutcome;
  task_id?: string | null;
  settlement_status?: string | null;
  site_reports: WebCompanionSiteReport[];
  site_ids: string[];
}
