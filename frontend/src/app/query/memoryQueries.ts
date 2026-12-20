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
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  HEAVY_QUERY_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";

export const memoryKeys = {
  root: () => ["memory"] as const,
  recentPrefix: () => [...memoryKeys.root(), "recent"] as const,
  recent: (params: MemoryRecentQueryParams) =>
    [
      ...memoryKeys.root(),
      "recent",
      Boolean(params.all),
      params.window ?? null,
      params.since ?? null,
      params.until ?? null,
    ] as const,
  projectStatePrefix: () => [...memoryKeys.root(), "projectState"] as const,
  projectState: (projectSlug: string) =>
    [...memoryKeys.root(), "projectState", projectSlug] as const,
  recallSession: (sessionId: string) =>
    [...memoryKeys.root(), "recallSession", sessionId] as const,
};

export function memoryRecentSnapshotQueryOptions(
  params: MemoryRecentQueryParams,
) {
  return queryOptions({
    queryKey: memoryKeys.recent(params),
    queryFn: (): Promise<RecentMemoryStateView> =>
      getRecentMemorySnapshot(params),
    networkMode: "always",
    retry: false,
    // 时间范围切换时保留上一批卡片，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function memoryProjectStateQueryOptions(projectSlug: string) {
  return queryOptions({
    queryKey: memoryKeys.projectState(projectSlug),
    queryFn: (): Promise<MemoryProjectStateView | null> =>
      getMemoryProjectState(projectSlug),
    networkMode: "always",
    retry: false,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: CONVERSATION_DETAIL_STALE_TIME_MS,
  });
}

export function memoryRecallSessionQueryOptions(sessionId: string) {
  return queryOptions({
    queryKey: memoryKeys.recallSession(sessionId),
    // 后端会话可能已过期被清理，返回 null 时由调用方回退创建新会话。
    queryFn: async (): Promise<MemoryRecallSession | null> => {
      const session = await getMemoryRecallSession(sessionId);
      return session ?? null;
    },
    networkMode: "always",
    retry: false,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
