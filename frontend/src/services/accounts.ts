import { invoke } from "@tauri-apps/api/core";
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
} from "../types/accounts";
import {
  syncConversations,
  type ConversationSyncTaskSnapshot,
} from "./conversations";

function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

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

export async function syncAllWebAccounts(
  params: { dryRun?: boolean } = {},
): Promise<ConversationSyncTaskSnapshot> {
  return syncConversations({
    source_id: null,
    adapter_id: null,
    record_kind: "web",
    dry_run: params.dryRun ?? false,
  });
}
