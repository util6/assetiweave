import type { QueryClient } from "@tanstack/react-query";
import type { TaskView } from "../../types/taskCenter";
import {
  brandIconRegistryKey,
  iconRegistrySettingsKey,
} from "../query/brandIconQueries";
import {
  isConversationSessionSyncKey,
  isWebConversationQueryKey,
} from "../query/conversationQueries";
import { providerKeys } from "../query/providerQueries";
import { stateDomainOfQueryKey, type StateDomain } from "../query/stateDomains";
import {
  isWebAccountTask,
  WEB_ACCOUNT_TASK_MATCH_KEYS,
} from "./webAccountTasks";

export type InvalidationCallback = (
  task: TaskView,
  queryClient: QueryClient,
) => void | Promise<void>;

/** 任务谓词：除精确 key 之外，允许按 kind / 分类的形态匹配（如 `account/web_*` 前缀）。 */
export type InvalidationMatcher = (task: TaskView) => boolean;

/**
 * 账号与网页任务：`conversationsync` 会顺带刷新账号口径，
 * 其余键一律从 `webAccountTasks` 的单一事实源派生。
 */
export const ACCOUNT_AND_WEB_SYNC_TASK_KEYS = [
  "conversationsync",
  "conversation/sync",
  ...WEB_ACCOUNT_TASK_MATCH_KEYS,
];

/**
 * 本地会话同步 / 会话数据维护：会话目录、详情、适配器与用量口径都要重新读。
 * 与 `ACCOUNT_AND_WEB_SYNC_TASK_KEYS` 的差别是这里覆盖 `session` 与 `web` 两种 recordKind。
 */
export const CONVERSATION_SESSION_SYNC_TASK_KEYS = [
  "conversationsync",
  "conversation/sync",
  "conversation/session_sync",
  "conversationdatamaintenance",
  "conversation/data_maintenance",
] as const;

/** 记忆生成 / 重建流水线：只刷新记忆读缓存，不打断正在进行的回忆会话。 */
export const MEMORY_TASK_KEYS = [
  "memory",
  "memory/recent",
  "memory/rebuild",
  "memory/pipeline",
] as const;

/** 模型价格同步与重算：只让用量看板的成本口径失效。 */
export const PRICING_SYNC_TASK_KEYS = [
  "modelpricingsync",
  "pricing/sync",
  "conversation/pricing_sync",
] as const;

/** 运行时主动探活等 provider 控制面流水线：只让全局 providers 树失效。 */
export const PROVIDER_OPS_TASK_KEYS = ["providerops", "provider/ops"] as const;

/** 远程图标清单同步 / 离线缓存终态：失效图标中心注册表与远程源设置。 */
export const BRAND_ICON_SYNC_TASK_KEYS = [
  "brandiconsync",
  "system/brand_icons",
] as const;

function hasInvalidateQueries(
  queryClient: QueryClient | undefined | null,
): queryClient is QueryClient {
  return typeof queryClient?.invalidateQueries === "function";
}

function resolveTaskTenantId(task: TaskView): string | null {
  return task.tenant_id ?? task.tenantId ?? null;
}

/**
 * 统一的租户 + 资源段匹配：`["tenant", tenantId, epoch, domain, ...]`。
 * 未声明租户的任务（系统级任务）不做租户过滤。
 */
function matchesScopedKey(
  key: readonly unknown[],
  targetTenantId: string | null,
  domain: string,
): boolean {
  if (!Array.isArray(key) || key[0] !== "tenant") return false;
  if (targetTenantId && key[1] !== targetTenantId) return false;
  return key[3] === domain;
}

/** 任务轨道：按租户 + 存储域判定，域形状来自 `stateDomains`（任务无 epoch，跨 epoch 生效）。 */
function ownedStateDomain(
  key: readonly unknown[],
  targetTenantId: string | null,
): StateDomain | null {
  if (!Array.isArray(key)) return null;
  if (targetTenantId && key[1] !== targetTenantId) return null;
  return stateDomainOfQueryKey(key);
}

export async function invalidateAccountsAndWebRecords(
  task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (typeof queryClient?.invalidateQueries !== "function") {
    return;
  }
  const targetTenantId = resolveTaskTenantId(task);
  await queryClient.invalidateQueries({
    predicate: (query) => {
      const key = query.queryKey;
      const domain = ownedStateDomain(key, targetTenantId);
      if (domain === "accounts") return true;
      // 网页账号变更只影响 web recordKind 的会话读数（适配器 / 目录 / 详情）。
      return (
        (domain === "conversations" || domain === "adapters") &&
        isWebConversationQueryKey(key)
      );
    },
  });
}

/**
 * 本地会话同步终态：会话目录 / 详情 / 适配器（不限 recordKind）、连带用量口径与账号，
 * 一次精准失效，避免整棵 `conversationKeys.root` 被无差别清空。
 */
export async function invalidateConversationSessionSync(
  task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (!hasInvalidateQueries(queryClient)) return;
  const targetTenantId = resolveTaskTenantId(task);
  await queryClient.invalidateQueries({
    predicate: (query) => {
      const key = query.queryKey;
      if (matchesScopedKey(key, targetTenantId, "usage")) return true;
      const domain = ownedStateDomain(key, targetTenantId);
      if (domain === "accounts" || domain === "adapters") return true;
      if (domain === "conversations") {
        return isConversationSessionSyncKey(key);
      }
      return false;
    },
  });
}

/** 记忆生成/重建终态：刷新近期快照与项目全量状态，保留进行中的 recall 会话。 */
export async function invalidateMemoryQueries(
  task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (!hasInvalidateQueries(queryClient)) return;
  const targetTenantId = resolveTaskTenantId(task);
  await queryClient.invalidateQueries({
    predicate: (query) => {
      const key = query.queryKey;
      if (!matchesScopedKey(key, targetTenantId, "memory")) return false;
      return key[4] !== "recallSession";
    },
  });
}

/** 模型价格同步终态：只让用量看板的成本口径失效。 */
export async function invalidateUsageQueries(
  task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (!hasInvalidateQueries(queryClient)) return;
  const targetTenantId = resolveTaskTenantId(task);
  await queryClient.invalidateQueries({
    predicate: (query) =>
      matchesScopedKey(query.queryKey, targetTenantId, "usage"),
  });
}

/** Provider 运行时探活终态：精准失效独立控制面的 `providers` 树。 */
export async function invalidateProviderOpsQueries(
  _task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (!hasInvalidateQueries(queryClient)) return;
  await queryClient.invalidateQueries({
    queryKey: providerKeys.root(),
  });
}

/** 远程图标中心同步终态：精确失效图标中心注册表与同步设置摘要。 */
export async function invalidateBrandIconQueries(
  _task: TaskView,
  queryClient: QueryClient,
): Promise<void> {
  if (!hasInvalidateQueries(queryClient)) return;
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: brandIconRegistryKey }),
    queryClient.invalidateQueries({ queryKey: iconRegistrySettingsKey }),
  ]);
}

/**
 * 领域自注册的查询缓存失效中心 (ADR-0017)
 * 业务领域按需自注册其关心的 task kind / category，在收到终态 Structural 事件时自动失效对应缓存。
 */
class TaskInvalidationRegistry {
  private handlers = new Map<string, Set<InvalidationCallback>>();
  private matchers: Array<{
    predicate: InvalidationMatcher;
    callback: InvalidationCallback;
  }> = [];

  /**
   * 注册指定 kind 或 category 的失效回调（大小写不敏感）
   * 返回注销函数
   */
  register(kindOrCategory: string, callback: InvalidationCallback): () => void {
    const key = kindOrCategory.toLowerCase();
    if (!this.handlers.has(key)) {
      this.handlers.set(key, new Set());
    }
    this.handlers.get(key)!.add(callback);

    return () => {
      const set = this.handlers.get(key);
      if (set) {
        set.delete(callback);
        if (set.size === 0) {
          this.handlers.delete(key);
        }
      }
    };
  }

  /**
   * 注册按谓词匹配的失效回调（用于 `account/web_*` 这类开放前缀分类）。
   * 返回注销函数
   */
  registerMatcher(
    predicate: InvalidationMatcher,
    callback: InvalidationCallback,
  ): () => void {
    const entry = { predicate, callback };
    this.matchers.push(entry);
    return () => {
      const index = this.matchers.indexOf(entry);
      if (index >= 0) {
        this.matchers.splice(index, 1);
      }
    };
  }

  /**
   * 触发失效回调：先按 kind / category 精确匹配，再跑谓词匹配。
   */
  async trigger(task: TaskView, queryClient: QueryClient): Promise<void> {
    const keys = [
      task.kind?.toLowerCase(),
      task.category?.toLowerCase(),
    ].filter((k): k is string => Boolean(k));

    const callbacks = new Set<InvalidationCallback>();
    for (const key of keys) {
      const set = this.handlers.get(key);
      if (set) {
        for (const cb of set) {
          callbacks.add(cb);
        }
      }
    }
    for (const { predicate, callback } of this.matchers) {
      try {
        if (predicate(task)) {
          callbacks.add(callback);
        }
      } catch (err) {
        console.error(
          `[taskInvalidationRegistry] matcher failed for task ${task.id}:`,
          err,
        );
      }
    }

    for (const cb of callbacks) {
      try {
        await cb(task, queryClient);
      } catch (err) {
        console.error(
          `[taskInvalidationRegistry] error running invalidation for task ${task.id}:`,
          err,
        );
      }
    }
  }
}

export const taskInvalidationRegistry = new TaskInvalidationRegistry();

for (const key of ACCOUNT_AND_WEB_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateAccountsAndWebRecords);
}
// 开放分类 `account/web_*` 由谓词天然覆盖，未来新增分类无需再登记。
taskInvalidationRegistry.registerMatcher(
  isWebAccountTask,
  invalidateAccountsAndWebRecords,
);

for (const key of CONVERSATION_SESSION_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateConversationSessionSync);
}

for (const key of MEMORY_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateMemoryQueries);
}

for (const key of PRICING_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateUsageQueries);
}

for (const key of PROVIDER_OPS_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateProviderOpsQueries);
}

for (const key of BRAND_ICON_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateBrandIconQueries);
}
