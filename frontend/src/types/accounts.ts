import type { ConversationSyncMode } from "../services/conversations";

export type AccountDomain = "web" | "acp";

export type AccountAuthType =
  | "browser_profile"
  | "cookie_jar"
  | "oauth_token"
  | "api_key"
  | "config_directory"
  | "none";

export type WebBrowserEngine = "chrome" | "edge";

export type AccountStatus =
  "active" | "expiring" | "needs_reauth" | "disabled" | "error";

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
  browser_engine?: WebBrowserEngine | null;
  browser_binary_stored_path?: string | null;
  profile_stored_path: string;
  source_id: string;
  keep_alive_enabled: boolean;
  keep_alive_interval_hours: number;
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
  browser_engine?: WebBrowserEngine | null;
  browser_binary_path?: string | null;
  keep_alive_enabled?: boolean;
  keep_alive_interval_hours?: number | null;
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
  // 后端 `AccountCreateParams.credentials`（application/accounts/params.rs）刻意不在
  // 前端镜像：UI 从不创建 acp 凭据账号（网页账号走导入/登录，acp 账号由 CLI 创建），
  // `createAccount` 目前无 UI 消费方。若将来 UI 需要创建 acp 账号，再补 `credentials`
  // 快照类型；在此显式声明，避免被误判为契约遗漏。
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

/** 静默枚举到的本机 Chrome / Edge Profile 元数据（零密钥/Cookie 访问）。 */
export interface SystemBrowserProfileView {
  browser_engine: WebBrowserEngine;
  profile_id: string;
  profile_name: string;
  account_email?: string | null;
  avatar_hint?: string | null;
  is_default_browser: boolean;
  is_last_used: boolean;
}

export interface WebAccountLoginParams {
  site_id: string;
  account_id?: string | null;
  target_url?: string | null;
  display_name?: string | null;
  keep_alive_enabled?: boolean;
}

/**
 * 批量网页同步参数；`mode` 复用对话同步模式联合类型，
 * 与后端 `ConversationSyncMode` 的 snake_case 线上取值一致。
 */
export interface WebAccountsSyncParams {
  account_ids?: string[];
  site_id?: string | null;
  mode?: ConversationSyncMode;
  allow_interactive?: boolean | null;
}

export interface WebAccountKeepaliveParams {
  account_id: string;
  enabled: boolean;
  interval_hours?: number | null;
}

export type ManualCredentialFormatKind = "curl" | "cookie_header" | "json";

export interface WebAccountBrowserImportParams {
  browser_engine: WebBrowserEngine;
  profile_id: string;
  site_ids?: string[];
  /** 单站点调用便捷字段；后端会与 `site_ids` 去重合并。 */
  site_id?: string | null;
  keep_alive_enabled?: boolean;
}

export type WebAccountImportItemStatus = "created" | "merged" | "failed";

export interface WebAccountBrowserImportItemResult {
  site_id: string;
  status: WebAccountImportItemStatus;
  account?: AccountView | null;
  error_code?: string | null;
  error_message?: string | null;
  recovery_hint?: string | null;
  retryable: boolean;
}

export interface WebAccountBrowserImportResult {
  browser_engine: WebBrowserEngine;
  profile_id: string;
  items: WebAccountBrowserImportItemResult[];
  created_count: number;
  merged_count: number;
  failed_count: number;
  task_id?: string | null;
}

export interface WebAccountManualImportParams {
  site_id: string;
  input: string;
  format?: ManualCredentialFormatKind | null;
  display_name?: string | null;
  keep_alive_enabled?: boolean;
}

export interface WebAccountManualImportResult {
  account: AccountView;
  created: boolean;
  format: ManualCredentialFormatKind;
}

export interface WebAccountLoginResult {
  account: AccountView;
  created: boolean;
}
