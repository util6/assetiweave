import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { getConversationUsageDashboard } from "../../services/usage";
import type {
  UsageDashboardDto,
  UsageDashboardFilter,
} from "../../types/usage";
import {
  HEAVY_QUERY_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";

export const usageKeys = {
  root: () => ["usage"] as const,
  dashboard: (filter: UsageDashboardFilter) =>
    [
      ...usageKeys.root(),
      "dashboard",
      filter.timeRange,
      filter.startDate ?? null,
      filter.endDate ?? null,
      filter.sourceId ?? null,
      filter.projectPath ?? null,
      filter.timezoneOffsetMinutes ?? 0,
    ] as const,
};

export function usageDashboardQueryOptions(filter: UsageDashboardFilter) {
  return queryOptions({
    queryKey: usageKeys.dashboard(filter),
    queryFn: (): Promise<UsageDashboardDto> =>
      getConversationUsageDashboard(filter),
    networkMode: "always",
    retry: false,
    // 时间范围/实例/项目筛选切换时保留上一份看板，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
