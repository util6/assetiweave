/**
 * @file types.ts — 统一站点驱动接口与请求执行器抽象（Wave 2 多站点扩展接缝）。
 */

export interface SiteRequest {
  url: string;
  method: "GET" | "POST";
  headers?: Record<string, string>;
  body?: string;
  signal?: AbortSignal;
}

export interface SiteResponse {
  status: number;
  url: string;
  body: string;
}

/**
 * 请求执行器抽象：驱动只描述「要发什么请求」，由执行器决定「在哪发」。
 * - `background` 执行器：后台 service worker 带凭据同源请求；
 * - `tab` 执行器（预留）：借用**已打开**的同源标签页执行，供后续强签名站点复用。
 * 任何执行器都**严禁**新建或弹出浏览器标签页。
 */
export interface RequestExecutor {
  readonly kind: "background" | "tab";
  fetch(request: SiteRequest): Promise<SiteResponse>;
}

export class ExecutorUnavailableError extends Error {
  readonly code = "executor_unavailable";

  constructor(message: string) {
    super(message);
    this.name = "ExecutorUnavailableError";
  }
}

/** 驱动发现的一个账号。`handle` 为驱动私有上下文，调度层不得解释。 */
export interface DiscoveredAccount {
  site_id: string;
  account_identifier: string;
  display_name: string | null;
  avatar_url: string | null;
  handle: unknown;
}

/** 服务端下发的该账号水位游标。 */
export interface AccountCursor {
  max_updated_at?: string | null;
  [key: string]: unknown;
}

export interface AccountSyncResult {
  account: DiscoveredAccount;
  sessions: unknown[];
  cursor: AccountCursor | null;
  listed_sessions: number;
  changed_sessions: number;
  skipped_sessions: number;
  error_code: string | null;
  error_message: string | null;
}

export interface SiteDriver {
  readonly siteId: string;
  discoverAccounts(signal?: AbortSignal): Promise<DiscoveredAccount[]>;
  syncAccountIncremental(
    account: DiscoveredAccount,
    cursor: AccountCursor | null,
    signal?: AbortSignal,
  ): Promise<AccountSyncResult>;
}
