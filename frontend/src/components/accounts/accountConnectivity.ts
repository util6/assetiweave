/**
 * 账号连通态五态模型与模型列表真值派生（纯函数，零 I/O，零驱动硬编码）。
 *
 * 所有状态只读取控制面快照字段：
 * - `enabled` / `available` / `state` / `authStatus` / `errorCode` / `message`
 * - `capabilities.probe_state` / `modelsRetained` / `models`
 */
import type {
  ProviderModelDescriptor,
  ProviderRuntimeRow,
} from "../../types/agentProviders";

export type AccountConnectivityStatus =
  "connected" | "unverified" | "auth_required" | "error" | "disabled";

export type AccountConnectivityTone =
  "create" | "update" | "remove" | "neutral";

export interface AccountConnectivity {
  status: AccountConnectivityStatus;
  tone: AccountConnectivityTone;
  label: string;
  /** 非自定义、且仅在 `probe_state !== "unprobed"` 时才承认的实时发现模型。 */
  discoveredModels: ProviderModelDescriptor[];
  discoveredModelCount: number;
  /** 后端标记本次展示的是上次探活保留的历史缓存，而非当前刷新结果。 */
  isStaleModelsCache: boolean;
  /** 整合 `errorCode` 与 `message` 的单行诊断文本。 */
  detail: string | null;
}

export interface GroupConnectivitySummary {
  connectedCount: number;
  issueCount: number;
  unverifiedCount: number;
  enabledCount: number;
  totalCount: number;
}

function formatDiagnostic(
  errorCode: string | null | undefined,
  message: string | null | undefined,
): string | null {
  const code = errorCode?.trim() ?? "";
  const msg = message?.trim() ?? "";
  if (code && msg) return `[${code}] ${msg}`;
  if (code) return `[${code}]`;
  if (msg) return msg;
  return null;
}

/** 未探活账号绝不暴露任何非自定义模型（即使缓存脏数据里残留）。 */
export function visibleModelsForAccount(
  row: Pick<ProviderRuntimeRow, "capabilities" | "models">,
): ProviderModelDescriptor[] {
  const probeState = row.capabilities.probe_state ?? "unprobed";
  if (probeState === "unprobed") {
    return row.models.filter((model) => model.is_custom);
  }
  return row.models;
}

/** 解析单账号的五态连通语义。 */
export function resolveAccountConnectivity(
  row: Pick<
    ProviderRuntimeRow,
    | "enabled"
    | "available"
    | "state"
    | "authStatus"
    | "capabilities"
    | "errorCode"
    | "message"
    | "models"
    | "modelsRetained"
  >,
): AccountConnectivity {
  const probeState = row.capabilities.probe_state ?? "unprobed";
  const discoveredModels =
    probeState === "unprobed"
      ? []
      : row.models.filter((model) => !model.is_custom);
  const detail = formatDiagnostic(row.errorCode, row.message);
  const isStaleModelsCache = Boolean(row.modelsRetained);

  const base = {
    discoveredModels,
    discoveredModelCount: discoveredModels.length,
    isStaleModelsCache,
    detail,
  };

  if (!row.enabled) {
    return {
      ...base,
      status: "disabled",
      tone: "neutral",
      label: "已停用",
    };
  }

  if (
    row.authStatus === "unauthenticated" ||
    row.errorCode === "auth_required"
  ) {
    return {
      ...base,
      status: "auth_required",
      tone: "remove",
      label: "凭证失效",
    };
  }

  if (row.state === "error" || Boolean(row.errorCode)) {
    return {
      ...base,
      status: "error",
      tone: "remove",
      label: "连接失败",
    };
  }

  if (row.available && row.state === "ready" && probeState === "confirmed") {
    return {
      ...base,
      status: "connected",
      tone: "create",
      label: "已连通",
    };
  }

  return {
    ...base,
    status: "unverified",
    tone: "update",
    label: "待探活",
  };
}

/** 汇总分组内账号的连通态分布，用于品牌组头展示。 */
export function summarizeGroupConnectivity(
  rows: Pick<
    ProviderRuntimeRow,
    | "enabled"
    | "available"
    | "state"
    | "authStatus"
    | "capabilities"
    | "errorCode"
    | "message"
    | "models"
    | "modelsRetained"
  >[],
): GroupConnectivitySummary {
  let connectedCount = 0;
  let issueCount = 0;
  let unverifiedCount = 0;
  let enabledCount = 0;

  for (const row of rows) {
    if (row.enabled) enabledCount += 1;
    const status = resolveAccountConnectivity(row).status;
    if (status === "connected") connectedCount += 1;
    else if (status === "auth_required" || status === "error") issueCount += 1;
    else if (status === "unverified") unverifiedCount += 1;
  }

  return {
    connectedCount,
    issueCount,
    unverifiedCount,
    enabledCount,
    totalCount: rows.length,
  };
}
