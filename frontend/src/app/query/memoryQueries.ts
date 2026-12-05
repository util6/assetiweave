import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import {
  getMemoryProjectState,
  getMemoryRecallSession,
  getRecentMemorySnapshot,
} from "../../services/memory";
import type {
  MemoryProjectStateView,
  MemoryRecallSession,
  MemoryRecentQueryParams,
  RecentMemoryStateView,
} from "../../types/memory";
import type { QueryScope } from "./catalogQueries";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  LOCAL_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";

export const memoryKeys = {
  root: (scope: QueryScope) =>
    ["tenant", scope.tenantId, scope.epoch, "memory"] as const,
  recentPrefix: (scope: QueryScope) =>
    [...memoryKeys.root(scope), "recent"] as const,
  recent: (scope: QueryScope, params: MemoryRecentQueryParams) =>
    [
      ...memoryKeys.root(scope),
      "recent",
      Boolean(params.all),
      params.window ?? null,
      params.since ?? null,
      params.until ?? null,
    ] as const,
  projectStatePrefix: (scope: QueryScope) =>
    [...memoryKeys.root(scope), "projectState"] as const,
  projectState: (scope: QueryScope, projectSlug: string) =>
    [...memoryKeys.root(scope), "projectState", projectSlug] as const,
  recallSession: (scope: QueryScope, sessionId: string) =>
    [...memoryKeys.root(scope), "recallSession", sessionId] as const,
};

export function memoryRecentSnapshotQueryOptions(
  scope: QueryScope,
  params: MemoryRecentQueryParams,
) {
  return queryOptions({
    queryKey: memoryKeys.recent(scope, params),
    queryFn: (): Promise<RecentMemoryStateView> =>
      getRecentMemorySnapshot(params),
    networkMode: "always",
    retry: false,
    // 时间范围切换时保留上一批卡片，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function memoryProjectStateQueryOptions(
  scope: QueryScope,
  projectSlug: string,
) {
  return queryOptions({
    queryKey: memoryKeys.projectState(scope, projectSlug),
    queryFn: (): Promise<MemoryProjectStateView | null> =>
      getMemoryProjectState(projectSlug),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: CONVERSATION_DETAIL_STALE_TIME_MS,
  });
}

export function memoryRecallSessionQueryOptions(
  scope: QueryScope,
  sessionId: string,
) {
  return queryOptions({
    queryKey: memoryKeys.recallSession(scope, sessionId),
    // 后端会话可能已过期被清理，返回 null 时由调用方回退创建新会话。
    queryFn: async (): Promise<MemoryRecallSession | null> => {
      const session = await getMemoryRecallSession(sessionId);
      return session ?? null;
    },
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
