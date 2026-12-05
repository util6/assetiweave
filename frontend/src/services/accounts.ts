import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import type {
  AccountCreateParams,
  AccountDeleteParams,
  AccountDeleteResult,
  AccountListParams,
  AccountSetEnabledParams,
  AccountUpdateParams,
  AccountVerifyParams,
  AccountVerifyResult,
  AccountView,
  SystemBrowserProfileView,
  WebAccountBrowserImportParams,
  WebAccountBrowserImportResult,
  WebAccountKeepaliveParams,
  WebAccountLoginParams,
  WebAccountLoginResult,
  WebAccountManualImportParams,
  WebAccountManualImportResult,
  WebAccountsSyncParams,
} from "../types/accounts";
import { normalizeTaskView, type TaskView } from "../types/taskCenter";

function cleanOptional(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed ? trimmed : null;
}

/** trim 后必填：返回规范化后的值，空串统一抛出带业务文案的错误。 */
function requireNonEmpty(value: string, message: string): string {
  const trimmed = value.trim();
  if (!trimmed) {
    throw new Error(message);
  }
  return trimmed;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * 运行时形状守卫：把任务 `result: unknown` 窄化为 `AccountView`。
 *
 * 只校验 UI 后续会下钻的必填字段（账号身份 + 可选的 `web_sync.site_id`），
 * 任一关键字段缺失或类型不符即返回 `null`，把「契约漂移」挡在渲染之前，
 * 避免 unchecked cast 演变成运行期 TypeError。
 */
function decodeAccountView(raw: unknown): AccountView | null {
  if (!isRecord(raw) || !isRecord(raw.account)) {
    return null;
  }
  const account = raw.account;
  const requiredStrings = [
    "id",
    "domain",
    "provider",
    "auth_type",
    "display_name",
    "status",
    "created_at",
    "updated_at",
  ] as const;
  for (const field of requiredStrings) {
    if (typeof account[field] !== "string") {
      return null;
    }
  }
  // `web_sync` 可缺省；一旦存在就必须是带字符串 `site_id` 的对象（组件会读它做站点标签）。
  if (raw.web_sync !== undefined && raw.web_sync !== null) {
    if (!isRecord(raw.web_sync) || typeof raw.web_sync.site_id !== "string") {
      return null;
    }
  }
  return raw as unknown as AccountView;
}

/**
 * 网页登录任务结果守卫。合法形状返回窄化后的结果，非法形状返回 `null`，
 * 调用方据此展示「结果不可识别，请重试」等温和降级提示，而非直接抛错。
 */
export function decodeWebAccountLoginResult(
  raw: unknown,
): WebAccountLoginResult | null {
  if (!isRecord(raw) || typeof raw.created !== "boolean") {
    return null;
  }
  const account = decodeAccountView(raw.account);
  if (!account) {
    return null;
  }
  return { account, created: raw.created };
}

export async function listAccounts(
  params: AccountListParams = {},
): Promise<AccountView[]> {
  const payload: AccountListParams = {
    domain: params.domain ?? null,
    provider: cleanOptional(params.provider),
    site_id: cleanOptional(params.site_id),
    status: params.status ?? null,
  };
  try {
    return await invoke<AccountView[]>("list_accounts", { params: payload });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function listWebAccounts(
  params: Omit<AccountListParams, "domain"> = {},
): Promise<AccountView[]> {
  return listAccounts({
    ...params,
    domain: "web",
  });
}

export async function getAccount(accountId: string): Promise<AccountView> {
  const id = requireNonEmpty(accountId, "Account id is required");
  return invoke<AccountView>("get_account", { accountId: id });
}

export async function createAccount(
  params: AccountCreateParams,
): Promise<AccountView> {
  const displayName = requireNonEmpty(
    params.display_name,
    "Account display name is required",
  );
  const provider = requireNonEmpty(params.provider, "Account provider is required");
  return invoke<AccountView>("create_account", {
    params: {
      ...params,
      provider,
      display_name: displayName,
      account_identifier: cleanOptional(params.account_identifier),
      avatar_url: cleanOptional(params.avatar_url),
      metadata_json: cleanOptional(params.metadata_json),
    },
  });
}

export async function updateAccount(
  params: AccountUpdateParams,
): Promise<AccountView> {
  const accountId = requireNonEmpty(params.account_id, "Account id is required");
  return invoke<AccountView>("update_account", {
    params: {
      ...params,
      account_id: accountId,
      display_name:
        params.display_name !== undefined
          ? cleanOptional(params.display_name)
          : undefined,
      account_identifier:
        params.account_identifier !== undefined
          ? cleanOptional(params.account_identifier)
          : undefined,
      avatar_url:
        params.avatar_url !== undefined
          ? cleanOptional(params.avatar_url)
          : undefined,
      metadata_json:
        params.metadata_json !== undefined
          ? cleanOptional(params.metadata_json)
          : undefined,
    },
  });
}

export async function setAccountEnabled(
  params: AccountSetEnabledParams,
): Promise<AccountView> {
  const accountId = requireNonEmpty(params.account_id, "Account id is required");
  return invoke<AccountView>("set_account_enabled", {
    params: {
      account_id: accountId,
      enabled: params.enabled,
    },
  });
}

export async function verifyAccount(
  accountId: string,
): Promise<AccountVerifyResult> {
  const id = requireNonEmpty(accountId, "Account id is required");
  const params: AccountVerifyParams = { account_id: id };
  return invoke<AccountVerifyResult>("verify_account", { params });
}

export async function deleteAccount(
  params: AccountDeleteParams,
): Promise<AccountDeleteResult> {
  const accountId = requireNonEmpty(params.account_id, "Account id is required");
  return invoke<AccountDeleteResult>("delete_account", {
    params: {
      account_id: accountId,
      purge_history: params.purge_history ?? false,
    },
  });
}

export async function listSystemBrowserProfiles(): Promise<
  SystemBrowserProfileView[]
> {
  return invoke<SystemBrowserProfileView[]>("list_system_browser_profiles");
}

function cleanIdList(values: string[] | undefined): string[] {
  const seen = new Set<string>();
  const cleaned: string[] = [];
  for (const value of values ?? []) {
    const trimmed = value.trim();
    if (trimmed && !seen.has(trimmed)) {
      seen.add(trimmed);
      cleaned.push(trimmed);
    }
  }
  return cleaned;
}

function buildBrowserImportPayload(params: WebAccountBrowserImportParams) {
  const profileId = requireNonEmpty(params.profile_id, "Browser profile id is required");
  const siteIds = cleanIdList(params.site_ids);
  const siteId = cleanOptional(params.site_id);
  if (siteId && !siteIds.includes(siteId)) {
    siteIds.push(siteId);
  }
  return {
    browser_engine: params.browser_engine,
    profile_id: profileId,
    site_ids: siteIds,
    site_id: siteId,
    keep_alive_enabled: params.keep_alive_enabled ?? false,
  };
}

export async function importWebAccountFromBrowserProfile(
  params: WebAccountBrowserImportParams,
): Promise<WebAccountBrowserImportResult> {
  return invoke<WebAccountBrowserImportResult>(
    "import_web_account_from_browser_profile",
    { params: buildBrowserImportPayload(params) },
  );
}

export async function startWebAccountBrowserImportTask(
  params: WebAccountBrowserImportParams,
): Promise<TaskView> {
  const raw = await invoke<unknown>("start_web_account_browser_import_task", {
    params: buildBrowserImportPayload(params),
  });
  return normalizeTaskView(raw);
}

export async function importWebAccountFromManualInput(
  params: WebAccountManualImportParams,
): Promise<WebAccountManualImportResult> {
  const siteId = requireNonEmpty(
    params.site_id,
    "Web account site id is required",
  );
  const input = requireNonEmpty(
    params.input,
    "Manual credential input is required",
  );
  return invoke<WebAccountManualImportResult>(
    "import_web_account_from_manual_input",
    {
      params: {
        site_id: siteId,
        input,
        format: params.format ?? null,
        display_name: cleanOptional(params.display_name),
        keep_alive_enabled: params.keep_alive_enabled ?? false,
      },
    },
  );
}

export async function startWebAccountLogin(
  params: WebAccountLoginParams,
): Promise<TaskView> {
  const siteId = requireNonEmpty(
    params.site_id,
    "Web account site id is required",
  );
  const raw = await invoke<unknown>("start_web_account_login", {
    params: {
      site_id: siteId,
      account_id: cleanOptional(params.account_id),
      target_url: cleanOptional(params.target_url),
      display_name: cleanOptional(params.display_name),
      keep_alive_enabled: params.keep_alive_enabled ?? false,
    },
  });
  return normalizeTaskView(raw);
}

export async function startWebAccountsSyncTask(
  params: WebAccountsSyncParams = {},
): Promise<TaskView> {
  const raw = await invoke<unknown>("start_web_accounts_sync_task", {
    params: {
      account_ids: cleanIdList(params.account_ids),
      site_id: cleanOptional(params.site_id),
      mode: params.mode ?? "incremental",
      allow_interactive: params.allow_interactive ?? null,
    },
  });
  return normalizeTaskView(raw);
}

export async function setWebAccountKeepalive(
  params: WebAccountKeepaliveParams,
): Promise<AccountView> {
  const accountId = requireNonEmpty(params.account_id, "Account id is required");
  return invoke<AccountView>("set_web_account_keepalive", {
    params: {
      account_id: accountId,
      enabled: params.enabled,
      interval_hours: params.interval_hours ?? null,
    },
  });
}

/**
 * 无交互凭据校验：headless whoami，只判断凭据是否仍然有效。
 *
 * UI 的「去验证 / 立即验证」接管续跑不再走这里——它需要弹出浏览器让用户完成登录，
 * 由 `startWebAccountsSyncTask({ allow_interactive: true })` 的账号同步流水线负责。
 */
export async function startWebAccountVerifyTask(
  params: AccountVerifyParams,
): Promise<TaskView> {
  const accountId = requireNonEmpty(params.account_id, "Account id is required");
  const raw = await invoke<unknown>("start_web_account_verify_task", {
    params: { account_id: accountId },
  });
  return normalizeTaskView(raw);
}
