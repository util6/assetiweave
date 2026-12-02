import type { TranslationKey } from "../../../i18n/messages";
import type {
  AccountAuthType,
  AccountStatus,
  AccountView,
  WebBrowserEngine,
} from "../../../types/accounts";

/** 账号管理弹窗与添加向导可选的网页站点。 */
export const WEB_ACCOUNT_SITES = [
  "chatgpt-web",
  "gemini-web",
  "qwen-web",
] as const;

export type WebAccountSiteId = (typeof WEB_ACCOUNT_SITES)[number];

export function isWebAccountSiteId(value: string): value is WebAccountSiteId {
  return (WEB_ACCOUNT_SITES as readonly string[]).includes(value);
}

/** `web_sync.site_id` 缺失时回退到 `account.provider`。 */
export function resolveAccountSiteId(account: AccountView): string {
  const siteId = account.web_sync?.site_id?.trim();
  if (siteId) {
    return siteId;
  }
  return account.account.provider.trim();
}

export function accountPrimaryLabel(account: AccountView): string {
  return (
    account.account.account_identifier?.trim() ||
    account.account.display_name.trim() ||
    resolveAccountSiteId(account)
  );
}

export interface WebAccountSiteGroup {
  siteId: string;
  accounts: AccountView[];
}

function compareAccounts(a: AccountView, b: AccountView): number {
  const aReauth = a.account.status === "needs_reauth" ? 0 : 1;
  const bReauth = b.account.status === "needs_reauth" ? 0 : 1;
  if (aReauth !== bReauth) {
    return aReauth - bReauth;
  }
  const byName = a.account.display_name.localeCompare(b.account.display_name);
  if (byName !== 0) {
    return byName;
  }
  return a.account.id.localeCompare(b.account.id);
}

export function groupWebAccountsBySite(
  accounts: AccountView[],
): WebAccountSiteGroup[] {
  const groups = new Map<string, AccountView[]>();
  for (const account of accounts) {
    const siteId = resolveAccountSiteId(account);
    const bucket = groups.get(siteId);
    if (bucket) {
      bucket.push(account);
    } else {
      groups.set(siteId, [account]);
    }
  }

  const siteOrder: string[] = [...WEB_ACCOUNT_SITES];
  return [...groups.entries()]
    .sort(([left], [right]) => {
      const leftIndex = siteOrder.indexOf(left);
      const rightIndex = siteOrder.indexOf(right);
      const leftRank = leftIndex === -1 ? Number.MAX_SAFE_INTEGER : leftIndex;
      const rightRank = rightIndex === -1 ? Number.MAX_SAFE_INTEGER : rightIndex;
      if (leftRank !== rightRank) {
        return leftRank - rightRank;
      }
      return left.localeCompare(right);
    })
    .map(([siteId, siteAccounts]) => ({
      siteId,
      accounts: [...siteAccounts].sort(compareAccounts),
    }));
}

export function siteLabelKey(siteId: string): TranslationKey {
  return `conversation.webAccounts.site.${siteId}` as TranslationKey;
}

export function authTypeLabelKey(authType: AccountAuthType): TranslationKey {
  return `conversation.webAccounts.authType.${authType}` as TranslationKey;
}

export function browserEngineLabelKey(
  engine: WebBrowserEngine,
): TranslationKey {
  return `conversation.webAccounts.browserEngine.${engine}` as TranslationKey;
}

export function statusLabelKey(status: AccountStatus): TranslationKey {
  return `conversation.webAccounts.status.${status}` as TranslationKey;
}

/** 账号锁定的浏览器内核；未记录时返回 null（等待登录流程再决定）。 */
export function resolveAccountBrowserEngine(
  account: AccountView,
): WebBrowserEngine | null {
  const engine = account.web_sync?.browser_engine;
  return engine === "chrome" || engine === "edge" ? engine : null;
}

export function formatAccountTimestamp(
  value: string | null | undefined,
  locale?: string,
): string | null {
  if (!value) {
    return null;
  }
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  return new Intl.DateTimeFormat(locale, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(date);
}

/**
 * `web_sync` 尚未暴露会话计数，先兼容读取 `metadata_json` 里的
 * `synced_sessions` / `session_count`；取不到时返回 null。
 */
export function parseSyncedSessionCount(account: AccountView): number | null {
  const raw = account.account.metadata_json;
  if (!raw) {
    return null;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== "object") {
    return null;
  }
  const record = parsed as Record<string, unknown>;
  for (const key of ["synced_sessions", "session_count"]) {
    const value = record[key];
    if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
      return Math.trunc(value);
    }
    if (typeof value === "string") {
      const numeric = Number(value);
      if (Number.isFinite(numeric) && numeric >= 0) {
        return Math.trunc(numeric);
      }
    }
  }
  return null;
}

export function isAccountKeepaliveEnabled(account: AccountView): boolean {
  return Boolean(account.web_sync?.keep_alive_enabled);
}

export function isAccountEnabled(account: AccountView): boolean {
  return account.account.status !== "disabled";
}

/** 把任意异常收敛成可展示的单行文案（服务层报错可能是 Error 或字符串）。 */
export function formatErrorMessage(
  error: unknown,
  fallback: string,
): string {
  if (error instanceof Error && error.message.trim()) {
    return error.message.trim();
  }
  if (typeof error === "string" && error.trim()) {
    return error.trim();
  }
  return fallback;
}
