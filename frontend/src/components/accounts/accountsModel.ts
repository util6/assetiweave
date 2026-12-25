/**
 * 一级「账号 → Agent 账号与凭证」的纯数据整形（工单 417）。
 *
 * 只做合并与派生，零 I/O：账号列表的真相源是控制面实例表（`instances`），
 * 健康/模型/能力来自缓存快照（`statuses`），二进制来源来自运行时台账（`runtimes`）。
 * 逐实例合并逻辑直接复用 `buildRuntimeRows`，这里只补账号资产字段
 * （目录策略 / 认证方式 / 账号标识 / 强调色 / 职责备注）并按引擎分组。
 */
import type {
  ProviderInstanceView,
  ProviderRuntimeRow,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
  ProviderStorageLayout,
} from "../../types/agentProviders";
import {
  buildRuntimeRows,
  resolveDisplayDriver,
} from "../runtime/runtimeModel";
import { resolveAccountConnectivity } from "./accountConnectivity";

/** 主力 Agent 与一等直连 API 的固定展示顺序。 */
export const ACCOUNT_BRANDS = [
  "codex",
  "claude",
  "antigravity",
  "opencode",
  "codebuddy",
  "direct_http",
] as const;

export type AccountBrandId = (typeof ACCOUNT_BRANDS)[number];
export type AccountBrandFilter = "all" | AccountBrandId;

const BRAND_LABELS: Record<string, string> = {
  codex: "Codex",
  claude: "Claude Code",
  antigravity: "Antigravity",
  opencode: "OpenCode",
  codebuddy: "CodeBuddy",
  direct_http: "直连 API (OpenAI)",
  generic_acp: "通用 ACP",
};

export function accountBrandLabel(brand: string): string {
  return BRAND_LABELS[brand] ?? brand;
}

/** 主力 ACP Agent 品牌顺序（不含 Direct HTTP API，后者归属「AI 接入 → API」）。 */
export const ACP_ACCOUNT_BRANDS = [
  "codex",
  "claude",
  "antigravity",
  "opencode",
  "codebuddy",
] as const;

export function accountBrandFilters(options?: {
  excludeDirectHttp?: boolean;
}): {
  id: AccountBrandFilter;
  label: string;
}[] {
  const brands = options?.excludeDirectHttp
    ? ACP_ACCOUNT_BRANDS
    : ACCOUNT_BRANDS;
  return [
    { id: "all", label: "全部" },
    ...brands.map((brand) => ({
      id: brand as AccountBrandFilter,
      label: accountBrandLabel(brand),
    })),
  ];
}

/** 账号行：运行时行 + 账号资产字段。 */
export interface AccountRow extends ProviderRuntimeRow {
  /** 展示用引擎品牌键（通用 ACP 实例折叠到具名台账驱动）。 */
  brand: string;
  storageLayout: ProviderStorageLayout;
  authMethod: string | null;
  accountIdentifier: string | null;
  accentColor: string | null;
  roleNotes: string | null;
  gatewayTemplateId: string | null;
  importSource: string | null;
  region: string | null;
  isolatedDir: string | null;
  sharedHomeDir: string | null;
  /** 本机该引擎唯一的原生槽位：置顶且不可删除。 */
  isNativeSlot: boolean;
}

export interface AccountBrandGroup {
  brand: string;
  label: string;
  rows: AccountRow[];
  /** 该引擎下已启用的账号数（含本机默认槽位）。 */
  enabledCount: number;
}

export function accountBrandOf(row: {
  driver: string;
  runtimeDriver?: string | null;
}): string {
  return resolveDisplayDriver(row);
}

function storageLayoutOf(
  instance: ProviderInstanceView | undefined,
): ProviderStorageLayout {
  return instance?.storageLayout ?? "native_primary";
}

/**
 * 合并三个读源成账号行。
 *
 * 只保留控制面实例表里真实存在的账号：运行时台账里「有驱动但没有任何实例」的行
 * 属于引擎台账的职责，不应出现在账号列表里冒充一个账号。
 */
export function buildAccountRows(input: {
  statuses: ProviderStatusSnapshot[];
  instances: ProviderInstanceView[];
  runtimes: ProviderRuntimeView[];
}): AccountRow[] {
  const { statuses, instances, runtimes } = input;
  const instanceById = new Map(
    instances.map((instance) => [instance.instanceId, instance]),
  );
  return buildRuntimeRows({ statuses, instances, runtimes })
    .filter((row) => instanceById.has(row.instanceId))
    .map((row) => {
      const instance = instanceById.get(row.instanceId)!;
      const storageLayout = storageLayoutOf(instance);
      return {
        ...row,
        brand: accountBrandOf(row),
        storageLayout,
        authMethod: instance.authMethod ?? null,
        accountIdentifier:
          instance.accountIdentifier ??
          statuses.find((status) => status.instance_id === row.instanceId)
            ?.account_identifier ??
          null,
        accentColor: instance.accentColor ?? null,
        roleNotes: instance.roleNotes ?? null,
        gatewayTemplateId: instance.gatewayTemplateId ?? null,
        importSource: instance.importSource ?? null,
        region: instance.region ?? null,
        isolatedDir: instance.isolatedDir ?? null,
        sharedHomeDir: instance.sharedHomeDir ?? null,
        isNativeSlot: storageLayout === "native_primary",
      };
    });
}

function brandRank(brand: string): number {
  const index = (ACCOUNT_BRANDS as readonly string[]).indexOf(brand);
  return index === -1 ? ACCOUNT_BRANDS.length : index;
}

/**
 * 按引擎分组：本机默认槽位永远置顶，其余受管账号按显示名排序。
 *
 * 「全部」筛选下五大主力 Agent 按固定顺序排在前面，长尾自定义 ACP 引擎排在后面；
 * 单一品牌筛选下只返回该引擎一个分组。
 */
export function groupAccountsByBrand(
  rows: AccountRow[],
  filter: AccountBrandFilter,
): AccountBrandGroup[] {
  const buckets = new Map<string, AccountRow[]>();
  for (const row of rows) {
    if (filter !== "all" && row.brand !== filter) continue;
    const bucket = buckets.get(row.brand);
    if (bucket) bucket.push(row);
    else buckets.set(row.brand, [row]);
  }
  return Array.from(buckets.entries())
    .sort(([left], [right]) => {
      const delta = brandRank(left) - brandRank(right);
      return delta !== 0 ? delta : left.localeCompare(right);
    })
    .map(([brand, bucket]) => ({
      brand,
      label: accountBrandLabel(brand),
      rows: bucket.slice().sort((left, right) => {
        if (left.isNativeSlot !== right.isNativeSlot) {
          return left.isNativeSlot ? -1 : 1;
        }
        return left.displayName.localeCompare(right.displayName);
      }),
      enabledCount: bucket.filter((row) => row.enabled).length,
    }));
}

/** 认证方式徽章文案；后端没给就如实显示「未登记」。 */
export function authMethodLabel(authMethod: string | null): string {
  if (!authMethod) return "未登记";
  return authMethod;
}

/** 目录策略徽章文案。 */
export function storageLayoutLabel(layout: ProviderStorageLayout): string {
  switch (layout) {
    case "native_primary":
      return "本机默认";
    case "auth_overlay":
      return "凭据隔离";
    case "isolated_data":
      return "数据隔离";
    default:
      return layout;
  }
}

/** 全宽画布的状态筛选：全部 / 已启用 / 已探活 / 需处理。 */
export type AccountStatusFilter = "all" | "enabled" | "probed" | "attention";

export function accountStatusFilters(): {
  id: AccountStatusFilter;
  label: string;
}[] {
  return [
    { id: "all", label: "全部" },
    { id: "enabled", label: "已启用" },
    { id: "probed", label: "已探活" },
    { id: "attention", label: "需处理" },
  ];
}

/** 账号画布的两种密度：卡片网格 / 紧凑列表。 */
export type AccountViewMode = "grid" | "list";

/**
 * 是否已探活：只看控制面能力快照的 `probe_state`，绝不按驱动名猜。
 *
 * 缺字段一律按「未探活」处理 —— 宁可显示空态引导探活，也不把声明当成实测。
 */
export function isAccountProbed(
  row: Pick<AccountRow, "capabilities">,
): boolean {
  return (row.capabilities.probe_state ?? "unprobed") !== "unprobed";
}

/**
 * 关键词匹配：显示名 / 账号标识（邮箱）/ 自由文本 `planLabel`，大小写不敏感。
 *
 * 空白查询等于不筛选，避免工具栏空串触发无意义的全量重排。
 */
export function matchesAccountQuery(row: AccountRow, query: string): boolean {
  const normalized = query.trim().toLowerCase();
  if (!normalized) return true;
  return [
    row.displayName,
    row.accountIdentifier ?? "",
    row.planLabel ?? "",
  ].some((field) => field.toLowerCase().includes(normalized));
}

export interface AccountListFilter {
  query: string;
  status: AccountStatusFilter;
}

/** 全宽画布的关键词 + 状态过滤；品牌维度仍交给 `groupAccountsByBrand`。 */
export function filterAccountRows(
  rows: AccountRow[],
  filter: AccountListFilter,
): AccountRow[] {
  return rows.filter((row) => {
    if (!matchesAccountQuery(row, filter.query)) return false;
    if (filter.status === "enabled") return row.enabled;
    if (filter.status === "probed") return isAccountProbed(row);
    if (filter.status === "attention") {
      const status = resolveAccountConnectivity(row).status;
      return (
        status === "unverified" ||
        status === "auth_required" ||
        status === "error"
      );
    }
    return true;
  });
}
