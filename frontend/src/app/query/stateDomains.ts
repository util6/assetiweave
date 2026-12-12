import { aiBusinessBindingsKey } from "../../store/settings/aiBindings";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import {
  accountKeys,
  webBridgeStatusKey,
  webCompanionInstancesKey,
} from "./accountQueries";
import {
  brandIconRegistryKey,
  iconRegistrySettingsKey,
} from "./brandIconQueries";
import { catalogKeys, type QueryScope } from "./catalogQueries";
import { conversationKeys } from "./conversationQueries";
import { providerKeys } from "./providerQueries";
import { tenantKeys } from "./QueryScopeProvider";
import { usageKeys } from "./usageQueries";

/**
 * 状态域闭集：`state_revisions` 的六行存储域，外加控制面 `providers` 域
 * （#345 / #350 / #353 / #378）。`providers` 不是 app.db `state_revisions` 的行，
 * 由独立 `control_plane.sqlite` 的 `PRAGMA data_version` 门铃以开放令牌发射；
 * 因此它是本映射表的域，但**不得**进入后端 `StateDomain` 枚举。
 * 这里是「域 → QueryKey」映射的唯一事实源：任务轨道
 * （`taskInvalidationRegistry`）与事件桥（`StateInvalidationBridge`）都从本模块派生。
 */
export type StateDomain =
  | "conversations"
  | "adapters"
  | "accounts"
  | "asset_sources"
  | "settings"
  | "tenants"
  | "providers";

/** 稳定顺序 = `state_revisions` 的行顺序，多域输出据此排序；`providers` 居末。 */
export const STATE_DOMAINS = [
  "conversations",
  "adapters",
  "accounts",
  "asset_sources",
  "settings",
  "tenants",
  "providers",
] as const satisfies readonly StateDomain[];

const STATE_DOMAIN_SET: ReadonlySet<string> = new Set(STATE_DOMAINS);

/** 一个域命中的 QueryKey 前缀集合（外加可选排除区）。 */
export interface StateDomainTarget {
  /** 命中任一前缀即属于该域。 */
  readonly prefixes: readonly (readonly unknown[])[];
  /** 前缀命中后仍需剔除的子区间（`adapters` 就住在 `conversations` 之下）。 */
  readonly exclusions?: readonly (readonly unknown[])[];
}

const EMPTY_TARGET: StateDomainTarget = { prefixes: [] };

/**
 * 每个存储域对应的失效前缀，全部由真实 key 工厂生成，禁止手写键形状。
 * `settings` 与 `tenants` 不是租户分片，因此不消费 `scope`。
 */
export const STATE_DOMAIN_PREFIXES: Record<
  StateDomain,
  (scope: QueryScope) => StateDomainTarget
> = {
  // 会话目录/详情/模型标签与派生 Token 用量统计同属 `conversations` 域；
  // 唯独 `adapters` 子树属于独立的 `adapters` 域，靠 exclusions 把两者切开。
  conversations: (scope) => ({
    prefixes: [conversationKeys.root(scope), usageKeys.root(scope)],
    exclusions: [conversationKeys.adaptersPrefix(scope)],
  }),
  adapters: (scope) => ({
    prefixes: [conversationKeys.adaptersPrefix(scope)],
  }),
  accounts: (scope) => ({ prefixes: [accountKeys.root(scope)] }),
  // 资产源（asset_sources）住在 catalog 域下，没有自己的 domain 字面量。
  asset_sources: (scope) => ({ prefixes: [catalogKeys.root(scope)] }),
  // 图标中心（#391）复用既有 `settings` 域：后端写事务同事务推进 `settings`
  // 修订，前端据此精准失效，绝不引入第 7 个状态域或无参全量刷新。
  settings: () => ({
    prefixes: [
      appSettingsKey,
      brandIconRegistryKey,
      iconRegistrySettingsKey,
      // 写绑定与 `save_app_settings` 同事务推进 `settings` 修订，因此写完即失效重读，
      // 不需要任何定时器去猜落盘时刻（ADR-0025）。
      aiBusinessBindingsKey,
      webBridgeStatusKey,
      webCompanionInstancesKey,
    ],
  }),
  tenants: () => ({ prefixes: [tenantKeys.all] }),
  // 控制面域不在租户分片内，也不消费 scope；前缀来自 provider 键工厂。
  // 「AI 业务绑定」读模型的能力门控结论来自控制面状态快照（探活/停用/卸载），因此同属本域。
  providers: () => ({
    prefixes: [providerKeys.root(), aiBusinessBindingsKey],
  }),
};

/** 历史事件 payload 兼容扩展表（已无运行时文件扩展令牌）。 */
const PAYLOAD_DOMAIN_EXPANSIONS: Readonly<
  Record<string, readonly StateDomain[]>
> = {};

/** 结构前缀匹配：`prefix` 必须整体落在 `key` 上，且不匹配兄弟域（`accounts2`）。 */
export function queryKeyMatchesPrefix(
  key: readonly unknown[],
  prefix: readonly unknown[],
): boolean {
  if (!Array.isArray(key) || !Array.isArray(prefix)) return false;
  if (key.length < prefix.length) return false;
  return prefix.every((segment, index) => Object.is(segment, key[index]));
}

/** `key` 是否落在该域的某个前缀内（并避开排除区）。 */
export function queryKeyMatchesStateDomain(
  key: unknown,
  target: StateDomainTarget,
): boolean {
  if (!Array.isArray(key)) return false;
  const hits = target.prefixes.some((prefix) =>
    queryKeyMatchesPrefix(key, prefix),
  );
  if (!hits) return false;
  return !target.exclusions?.some((prefix) =>
    queryKeyMatchesPrefix(key, prefix),
  );
}

/** 把 key 的 tenant/epoch 段还原成 scope，供与该域前缀做结构比对。 */
function scopeOfQueryKey(key: readonly unknown[]): QueryScope {
  return {
    tenantId: typeof key[1] === "string" ? key[1] : "",
    epoch: typeof key[2] === "number" ? key[2] : 0,
  };
}

/**
 * 反向映射：QueryKey 归属于哪个存储域。`memory` / `tasks` 等非存储域
 * 键一律返回 null，让调用方自行决定是否处理。
 */
export function stateDomainOfQueryKey(key: unknown): StateDomain | null {
  if (!Array.isArray(key) || key.length === 0) return null;
  const scope = scopeOfQueryKey(key);
  for (const domain of STATE_DOMAINS) {
    if (queryKeyMatchesStateDomain(key, STATE_DOMAIN_PREFIXES[domain](scope))) {
      return domain;
    }
  }
  return null;
}

/**
 * 把事件 payload 的开放 token 列表解析成真实的存储域集合。
 * 未知 token（未来新增域或已退役的扩展令牌）被安静丢弃。
 */
export function resolveStateDomains(tokens: readonly unknown[]): StateDomain[] {
  if (!Array.isArray(tokens)) return [];
  const resolved = new Set<StateDomain>();
  for (const token of tokens) {
    if (typeof token !== "string") continue;
    const expanded = PAYLOAD_DOMAIN_EXPANSIONS[token];
    if (expanded) {
      for (const domain of expanded) resolved.add(domain);
      continue;
    }
    if (STATE_DOMAIN_SET.has(token)) resolved.add(token as StateDomain);
  }
  return STATE_DOMAINS.filter((domain) => resolved.has(domain));
}

/** 供调用方在拿不到 scope 时安全跳过（例如挂载初期还没有活跃租户）。 */
export function stateDomainTarget(
  domain: StateDomain,
  scope: QueryScope | null,
): StateDomainTarget {
  return scope ? STATE_DOMAIN_PREFIXES[domain](scope) : EMPTY_TARGET;
}
