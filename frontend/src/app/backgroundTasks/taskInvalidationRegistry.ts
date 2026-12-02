import type { QueryClient } from "@tanstack/react-query";
import type { TaskView } from "../../types/taskCenter";

export type InvalidationCallback = (
  task: TaskView,
  queryClient: QueryClient,
) => void | Promise<void>;

export const ACCOUNT_AND_WEB_SYNC_TASK_KEYS = [
  "conversationsync",
  "conversation/sync",
  "websync",
  "web_sync",
  "web/sync",
  "webaccountsync",
  "webaccountlogin",
  "webaccountimport",
  "webaccountverify",
  "webaccountkeepalive",
  "accountverify",
  "accountsync",
  "accounts/sync",
  "accounts/login",
  "accounts/import",
  "accounts/verify",
  "account/sync",
  "account/login",
  "account/import",
  "account/verify",
  // 后端 `TaskKind::default_category_string()` 的真实分类取值：
  // `account/web_login`、`account/web_import`、`account/web_verify`、`account/web_sync`、`account/web_keepalive`。
  "account/web_login",
  "account/web_import",
  "account/web_verify",
  "account/web_sync",
  "account/web_keepalive",
] as const;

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
      if (!Array.isArray(key) || key[0] !== "tenant") {
        return false;
      }
      if (targetTenantId && key[1] !== targetTenantId) {
        return false;
      }
      if (key[3] === "accounts") {
        return true;
      }
      return (
        key[3] === "conversations" &&
        (key[4] === "sessions" ||
          key[4] === "adapters" ||
          key[4] === "detail") &&
        key[5] === "web"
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
      if (!Array.isArray(key) || key[0] !== "tenant") return false;
      if (targetTenantId && key[1] !== targetTenantId) return false;
      if (key[3] === "accounts" || key[3] === "usage") return true;
      return (
        key[3] === "conversations" &&
        (key[4] === "adapters" || key[4] === "sessions" || key[4] === "detail")
      );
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

/**
 * 领域自注册的查询缓存失效中心 (ADR-0017)
 * 业务领域按需自注册其关心的 task kind / category，在收到终态 Structural 事件时自动失效对应缓存。
 */
class TaskInvalidationRegistry {
  private handlers = new Map<string, Set<InvalidationCallback>>();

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
   * 触发失效回调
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

for (const key of CONVERSATION_SESSION_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateConversationSessionSync);
}

for (const key of MEMORY_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateMemoryQueries);
}

for (const key of PRICING_SYNC_TASK_KEYS) {
  taskInvalidationRegistry.register(key, invalidateUsageQueries);
}
