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
  WebAccountManualImportParams,
  WebAccountManualImportResult,
  WebAccountsSyncParams,
} from "../types/accounts";
import { normalizeTaskView, type TaskView } from "../types/taskCenter";
import {
  syncConversations,
  type ConversationSyncTaskSnapshot,
} from "./conversations";

function cleanOptional(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed ? trimmed : null;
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
  const id = accountId.trim();
  if (!id) {
    throw new Error("Account id is required");
  }
  return invoke<AccountView>("get_account", { accountId: id });
}

export async function createAccount(
  params: AccountCreateParams,
): Promise<AccountView> {
  const displayName = params.display_name.trim();
  const provider = params.provider.trim();
  if (!provider) {
    throw new Error("Account provider is required");
  }
  if (!displayName) {
    throw new Error("Account display name is required");
  }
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
  const accountId = params.account_id.trim();
  if (!accountId) {
    throw new Error("Account id is required");
  }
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
  const accountId = params.account_id.trim();
  if (!accountId) {
    throw new Error("Account id is required");
  }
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
  const id = accountId.trim();
  if (!id) {
    throw new Error("Account id is required");
  }
  const params: AccountVerifyParams = { account_id: id };
  return invoke<AccountVerifyResult>("verify_account", { params });
}

export async function deleteAccount(
  params: AccountDeleteParams,
): Promise<AccountDeleteResult> {
  const accountId = params.account_id.trim();
  if (!accountId) {
    throw new Error("Account id is required");
  }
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
  const profileId = params.profile_id.trim();
  if (!profileId) {
    throw new Error("Browser profile id is required");
  }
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
  const siteId = params.site_id.trim();
  if (!siteId) {
    throw new Error("Web account site id is required");
  }
  const input = params.input.trim();
  if (!input) {
    throw new Error("Manual credential input is required");
  }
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
  const siteId = params.site_id.trim();
  if (!siteId) {
    throw new Error("Web account site id is required");
  }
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
  const accountId = params.account_id.trim();
  if (!accountId) {
    throw new Error("Account id is required");
  }
  return invoke<AccountView>("set_web_account_keepalive", {
    params: {
      account_id: accountId,
      enabled: params.enabled,
      interval_hours: params.interval_hours ?? null,
    },
  });
}

export async function startWebAccountVerifyTask(
  params: AccountVerifyParams,
): Promise<TaskView> {
  const accountId = params.account_id.trim();
  if (!accountId) {
    throw new Error("Account id is required");
  }
  const raw = await invoke<unknown>("start_web_account_verify_task", {
    params: { account_id: accountId },
  });
  return normalizeTaskView(raw);
}

/**
 * 单账号同步沿用既有的 source 维度对话同步桥：调用方手里只有
 * `web_sync.source_id`，尚未持有账号 id，因此保持 `syncConversations` 入口。
 * 批量同步则统一走 `start_web_accounts_sync_task`，返回任务中心的 `TaskView`。
 */
export async function syncWebAccount(params: {
  sourceId: string;
  adapterId?: string | null;
  dryRun?: boolean;
}): Promise<ConversationSyncTaskSnapshot> {
  const sourceId = params.sourceId.trim();
  if (!sourceId) {
    throw new Error("Web account source id is required");
  }
  return syncConversations({
    source_id: sourceId,
    adapter_id: cleanOptional(params.adapterId),
    record_kind: "web",
    dry_run: params.dryRun ?? false,
  });
}

export async function syncAllWebAccounts(): Promise<TaskView> {
  return startWebAccountsSyncTask();
}
