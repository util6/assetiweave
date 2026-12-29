import { queryOptions } from "@tanstack/react-query";
import {
  getOrchestrationRun,
  listOrchestrationRuns,
} from "../../services/orchestration";
import type {
  CapabilityRunDetail,
  CapabilityRunRecord,
  RunListParams,
} from "../../types/orchestration";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  HEAVY_QUERY_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";

/**
 * Query key factories for AI orchestration runs and gates (ADR-0031 T07).
 */
export const orchestrationKeys = {
  root: () => ["orchestration"] as const,
  runs: () => ["orchestration", "runs"] as const,
  runsList: (params: RunListParams = {}) =>
    [
      "orchestration",
      "runs",
      params.capabilityId ?? null,
      params.status ?? null,
      params.limit ?? null,
      params.offset ?? null,
    ] as const,
  runDetail: (id: string) => ["orchestration", "runs", id] as const,
  gates: () => ["orchestration", "gates"] as const,
};

export function orchestrationRunsQueryOptions(params: RunListParams = {}) {
  return queryOptions({
    queryKey: orchestrationKeys.runsList(params),
    queryFn: (): Promise<CapabilityRunRecord[]> =>
      listOrchestrationRuns(params),
    networkMode: "always",
    retry: false,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function orchestrationRunDetailQueryOptions(runId: string) {
  return queryOptions({
    queryKey: orchestrationKeys.runDetail(runId),
    queryFn: (): Promise<CapabilityRunDetail | null> =>
      getOrchestrationRun(runId),
    networkMode: "always",
    retry: false,
    gcTime: HEAVY_QUERY_GC_TIME_MS,
    staleTime: CONVERSATION_DETAIL_STALE_TIME_MS,
  });
}
