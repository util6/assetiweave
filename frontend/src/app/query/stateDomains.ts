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
import { catalogKeys } from "./catalogQueries";
import { conversationKeys } from "./conversationQueries";
import { memoryKeys } from "./memoryQueries";
import { orchestrationKeys } from "./orchestrationQueries";
import { providerKeys } from "./providerQueries";
import { usageKeys } from "./usageQueries";

/**
 * 状态域闭集：`state_revisions` 的六行存储域，外加控制面 `providers` 域
 * （#345 / #350 / #353 / #378 / #437 / ADR-0031 T07）。`providers` 不是 app.db `state_revisions` 的行，
 * 由独立 `control_plane.sqlite` 的 `PRAGMA data_version` 门铃以开放令牌发射；
 * 因此它是本映射表的域，但**不得**进入后端 `StateDomain` 枚举。
 * 这里是「域 → QueryKey」映射的唯一事实源：任务轨道
 * （`taskInvalidationRegistry`）与事件桥（`StateInvalidationBridge`）都从本模块派生。
 */
export type StateDomain =
  | "conversations"
  | "adapters"
  | "accounts"
  | "skills"
  | "settings"
  | "orchestration"
  | "providers";

/** 稳定顺序 = `state_revisions` 的行顺序，多域输出据此排序；`providers` 居末。 */
export const STATE_DOMAINS = [
  "conversations",
  "adapters",
  "accounts",
  "skills",
  "settings",
  "orchestration",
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

/**
 * 每个存储域对应的失效前缀，全部由真实 key 工厂生成，禁止手写键形状。
 */
export const STATE_DOMAIN_PREFIXES: Record<
  StateDomain,
  () => StateDomainTarget
> = {
  // 会话目录/详情/模型标签/Skill 调用统计与派生 Token 用量统计同属 `conversations` 域；
  // 唯独 `adapters` 子树属于独立的 `adapters` 域，靠 exclusions 把两者切开。
  conversations: () => ({
    prefixes: [
      conversationKeys.root(),
      usageKeys.root(),
      memoryKeys.backlogPrefix(),
    ],
    exclusions: [conversationKeys.adaptersPrefix()],
  }),
  adapters: () => ({
    prefixes: [conversationKeys.adaptersPrefix()],
  }),
  accounts: () => ({ prefixes: [accountKeys.root()] }),
  // Skill 域（skills）在前端挂于 catalog 查询前缀下，同时刷新会话详情胶囊与 Skill 调用统计（#537/#539）。
  skills: () => ({
    prefixes: [
      catalogKeys.root(),
      conversationKeys.detailPrefix(),
      conversationKeys.skillInvocationsPrefix(),
    ],
  }),
  // 图标中心（#391）复用既有 `settings` 域：后端写事务同事务推进 `settings`
  // 修订，前端据此精准失效，绝不引入第 6 个存储域或无参全量刷新。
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
  // 统一内部 AI 编排账本（ADR-0031 T07）：Run/Task/Attempt/Gate/Automation 写事务推进此域，
  // 联动刷新 Memory 积压、近期切片与完整项目树，确保逐批落盘即刻可见。
  orchestration: () => ({
    prefixes: [
      orchestrationKeys.root(),
      memoryKeys.backlogPrefix(),
      memoryKeys.recentPrefix(),
      memoryKeys.projectStatePrefix(),
    ],
  }),
  // 控制面域前缀来自 provider 键工厂。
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

/**
 * 反转查询客户端内属于指定存储域的全部缓存键（统一走 `queryKeyMatchesStateDomain`）。
 */
export async function invalidateStateDomain(
  queryClient: {
    invalidateQueries: (filters: {
      predicate: (query: { queryKey: readonly unknown[] }) => boolean;
    }) => Promise<unknown>;
  },
  domain: StateDomain,
): Promise<void> {
  const target = STATE_DOMAIN_PREFIXES[domain]();
  await queryClient.invalidateQueries({
    predicate: (query) => queryKeyMatchesStateDomain(query.queryKey, target),
  });
}

/**
 * 反向映射：QueryKey 归属于哪个存储域。`memory` / `tasks` 等非该映射
 * 涵盖的键一律返回 null（`orchestration` 已纳入存储域映射）。
 */
export function stateDomainOfQueryKey(key: unknown): StateDomain | null {
  if (!Array.isArray(key) || key.length === 0) return null;
  for (const domain of STATE_DOMAINS) {
    if (queryKeyMatchesStateDomain(key, STATE_DOMAIN_PREFIXES[domain]())) {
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

export function stateDomainTarget(domain: StateDomain): StateDomainTarget {
  return STATE_DOMAIN_PREFIXES[domain]();
}
