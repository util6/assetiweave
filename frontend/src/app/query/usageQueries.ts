import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { getConversationUsageDashboard } from "../../services/usage";
import type {
  UsageDashboardDto,
  UsageDashboardFilter,
} from "../../types/usage";
import type { QueryScope } from "./catalogQueries";
import { LOCAL_GC_TIME_MS, LOCAL_READ_STALE_TIME_MS } from "./cachePolicy";

export const usageKeys = {
  root: (scope: QueryScope) =>
    ["tenant", scope.tenantId, scope.epoch, "usage"] as const,
  dashboard: (scope: QueryScope, filter: UsageDashboardFilter) =>
    [
      ...usageKeys.root(scope),
      "dashboard",
      filter.timeRange ?? null,
      filter.startDate ?? null,
      filter.endDate ?? null,
      filter.sourceId ?? null,
      filter.projectPath ?? null,
      filter.timezoneOffsetMinutes ?? 0,
    ] as const,
};

export function usageDashboardQueryOptions(
  scope: QueryScope,
  filter: UsageDashboardFilter,
) {
  return queryOptions({
    queryKey: usageKeys.dashboard(scope, filter),
    queryFn: (): Promise<UsageDashboardDto> =>
      getConversationUsageDashboard(filter),
    networkMode: "always",
    retry: false,
    // 时间范围/实例/项目筛选切换时保留上一份看板，避免整页骨架闪烁。
    placeholderData: keepPreviousData,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
