import { QueryClient } from "@tanstack/react-query";
import {
  CONVERSATION_DETAIL_MAX_CACHED,
  LOCAL_GC_TIME_MS,
} from "./cachePolicy";

export function createAppQueryClient(): QueryClient {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        gcTime: LOCAL_GC_TIME_MS,
        refetchOnWindowFocus: false,
        retry: false,
      },
    },
  });
  attachConversationDetailLru(queryClient, CONVERSATION_DETAIL_MAX_CACHED);
  return queryClient;
}

/**
 * 匹配 `conversationKeys.detail(scope, recordKind, sessionId)`，即
 * `["tenant", tenantId, epoch, "conversations", "detail", recordKind, sessionId]`。
 */
export function isConversationDetailQueryKey(
  queryKey: readonly unknown[],
): boolean {
  return (
    Array.isArray(queryKey) &&
    queryKey[0] === "tenant" &&
    queryKey[3] === "conversations" &&
    queryKey[4] === "detail"
  );
}

/**
 * 会话详情缓存体量最大（整段对话内容），长期运行会无限增长。
 * 这里在每次详情查询成功写入后做一次 LRU 上限淘汰：
 * 只淘汰没有活跃观察者（已离开详情页）的最久未更新条目，
 * 正在查看的详情永远不会被移除。
 */
export function attachConversationDetailLru(
  queryClient: QueryClient,
  maxEntries: number = CONVERSATION_DETAIL_MAX_CACHED,
): () => void {
  if (!Number.isFinite(maxEntries) || maxEntries <= 0) {
    return () => undefined;
  }
  return queryClient.getQueryCache().subscribe((event) => {
    if (event.type !== "updated" || event.action.type !== "success") {
      return;
    }
    if (!isConversationDetailQueryKey(event.query.queryKey)) {
      return;
    }
    pruneConversationDetailCache(queryClient, maxEntries);
  });
}

function pruneConversationDetailCache(
  queryClient: QueryClient,
  maxEntries: number,
): void {
  const detailQueries = queryClient
    .getQueryCache()
    .getAll()
    .filter((query) => isConversationDetailQueryKey(query.queryKey));

  let overflow = detailQueries.length - maxEntries;
  if (overflow <= 0) return;

  const evictionCandidates = detailQueries
    .filter((query) => query.getObserversCount() === 0)
    .sort((left, right) => {
      const leftAt = left.state.dataUpdatedAt ?? 0;
      const rightAt = right.state.dataUpdatedAt ?? 0;
      return leftAt - rightAt;
    });

  for (const query of evictionCandidates) {
    if (overflow <= 0) break;
    queryClient.removeQueries({ exact: true, queryKey: query.queryKey });
    overflow -= 1;
  }
}
