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
  WebBridgePairingCodeView,
  WebBridgeStatusView,
  WebCompanionInstanceView,
  WebCompanionSyncParams,
  WebCompanionSyncResult,
} from "../types/accounts";
import { normalizeTaskView, type TaskView } from "../types/taskCenter";

export const DEFAULT_LOCAL_WEB_BRIDGE_PORT = 47329;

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

/**
 * 运行时形状守卫：把伴侣同步任务 `result: unknown` 窄化为 `WebCompanionSyncResult`。
 * 无在线伴侣时据此识别 `companion_offline` 摘要，驱动右上角温和通知。
 */
export function decodeWebCompanionSyncResult(
  raw: unknown,
): WebCompanionSyncResult | null {
  if (!isRecord(raw) || typeof raw.outcome !== "string") {
    return null;
  }
  return {
    outcome: raw.outcome,
    task_id: typeof raw.task_id === "string" ? raw.task_id : null,
    settlement_status:
      typeof raw.settlement_status === "string" ? raw.settlement_status : null,
    site_reports: Array.isArray(raw.site_reports)
      ? (raw.site_reports as WebCompanionSyncResult["site_reports"])
      : [],
    site_ids: Array.isArray(raw.site_ids)
      ? raw.site_ids.filter((item): item is string => typeof item === "string")
      : [],
  };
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
  const provider = requireNonEmpty(
    params.provider,
    "Account provider is required",
  );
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

export async function getLocalWebBridgeStatus(): Promise<WebBridgeStatusView> {
  try {
    return await invoke<WebBridgeStatusView>("get_local_web_bridge_status");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      server_id: "preview",
      running: false,
      port: DEFAULT_LOCAL_WEB_BRIDGE_PORT,
      diagnostic: null,
      extension_dir: null,
      paired_instance_count: 0,
      online_instance_count: 0,
      pairing_code_pending: false,
    };
  }
}

export async function setLocalWebBridgePort(
  port: number,
): Promise<WebBridgeStatusView> {
  if (!Number.isInteger(port) || port < 1024 || port > 65535) {
    throw new Error("Local web bridge port must be between 1024 and 65535");
  }
  return invoke<WebBridgeStatusView>("set_local_web_bridge_port", { port });
}

export async function generateLocalWebBridgePairingCode(): Promise<WebBridgePairingCodeView> {
  return invoke<WebBridgePairingCodeView>(
    "generate_local_web_bridge_pairing_code",
  );
}

export async function listWebCompanionInstances(): Promise<
  WebCompanionInstanceView[]
> {
  try {
    return await invoke<WebCompanionInstanceView[]>(
      "list_web_companion_instances",
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function revokeWebCompanionInstance(
  instanceId: string,
): Promise<boolean> {
  const id = requireNonEmpty(instanceId, "Companion instance id is required");
  return invoke<boolean>("revoke_web_companion_instance", {
    instanceId: id,
  });
}

export async function startWebCompanionSyncTask(
  params: WebCompanionSyncParams = {},
): Promise<TaskView> {
  const accountIdentifiers = params.account_identifiers
    ? cleanIdList(params.account_identifiers)
    : null;
  const raw = await invoke<unknown>("start_web_companion_sync_task", {
    params: {
      site_ids: cleanIdList(params.site_ids),
      account_identifiers:
        accountIdentifiers && accountIdentifiers.length > 0
          ? accountIdentifiers
          : null,
      mode: params.mode ?? "incremental",
    },
  });
  return normalizeTaskView(raw);
}
