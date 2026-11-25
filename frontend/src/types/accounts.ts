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
