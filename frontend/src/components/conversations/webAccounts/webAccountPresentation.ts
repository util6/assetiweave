import type { TranslationKey } from "../../../i18n/messages";
import type {
  AccountAuthType,
  AccountStatus,
  AccountView,
  WebCompanionInstanceView,
} from "../../../types/accounts";

/** 账号管理弹窗支持展示与分组的网页站点。 */
export const WEB_ACCOUNT_SITES = [
  "chatgpt-web",
  "gemini-web",
  "qwen-web",
  "doubao-web",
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
  const aDisabled = a.account.status === "disabled" ? 1 : 0;
  const bDisabled = b.account.status === "disabled" ? 1 : 0;
  if (aDisabled !== bDisabled) {
    return aDisabled - bDisabled;
  }
  const byName = accountPrimaryLabel(a).localeCompare(accountPrimaryLabel(b));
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
      const rightRank =
        rightIndex === -1 ? Number.MAX_SAFE_INTEGER : rightIndex;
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

export function statusLabelKey(status: AccountStatus): TranslationKey {
  return `conversation.webAccounts.status.${status}` as TranslationKey;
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

export function formatCountdownSeconds(totalSeconds: number): string {
  const clamped = Math.max(0, Math.floor(totalSeconds));
  const minutes = Math.floor(clamped / 60);
  const seconds = clamped % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export function companionInstanceLabel(
  instance: WebCompanionInstanceView,
): string {
  const browser = instance.browser.trim();
  const profile = instance.profile_label?.trim();
  return profile ? `${browser} · ${profile}` : browser;
}

/**
 * 已同步会话数：优先读读模型直接字段 `synced_session_count`；
 * 旧数据缺失时回退到 `metadata_json` 里的 `synced_sessions` / `session_count`。
 */
export function parseSyncedSessionCount(account: AccountView): number | null {
  const direct = account.synced_session_count;
  if (typeof direct === "number" && Number.isFinite(direct) && direct >= 0) {
    return Math.trunc(direct);
  }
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

export function isAccountEnabled(account: AccountView): boolean {
  return account.account.status !== "disabled";
}
