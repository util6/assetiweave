/**
 * Provider 控制面（独立 `control_plane.sqlite`）查询键与查询选项（#378 / #379）。
 *
 * 控制面状态与 app.db 的租户分片相互独立，因此 provider 键不带 tenant/epoch 段。
 * `stateDomains` 的 `providers` 域从这里派生失效前缀，`StateInvalidationBridge`
 * 据此在收到 `state-invalidated { domains: ["providers"] }` 时精准失效；
 * 探活任务的终态失效也复用同一棵树。
 */
import { queryOptions } from "@tanstack/react-query";
import {
  getAcpMarketCatalog,
  listAccountUsageSources,
  listProviderInstances,
  listProviderRuntimes,
  listProviderStatuses,
} from "../../services/agentProviders";
import type {
  AccountUsageSource,
  AcpMarketCatalogView,
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { LOCAL_GC_TIME_MS, LOCAL_READ_STALE_TIME_MS } from "./cachePolicy";

export const providerKeys = {
  root: () => ["providers"] as const,
  statuses: () => [...providerKeys.root(), "statuses"] as const,
  instances: () => [...providerKeys.root(), "instances"] as const,
  runtimes: () => [...providerKeys.root(), "runtimes"] as const,
  acpMarket: () => [...providerKeys.root(), "acpMarket"] as const,
  usageSources: () => [...providerKeys.root(), "usageSources"] as const,
  models: (instanceId: string) =>
    [...providerKeys.root(), "models", instanceId] as const,
};

export function providerStatusesQueryOptions() {
  return queryOptions({
    queryKey: providerKeys.statuses(),
    queryFn: (): Promise<ProviderStatusSnapshot[]> => listProviderStatuses(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function providerInstancesQueryOptions() {
  return queryOptions({
    queryKey: providerKeys.instances(),
    queryFn: (): Promise<ProviderInstanceView[]> => listProviderInstances(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function providerRuntimesQueryOptions() {
  return queryOptions({
    queryKey: providerKeys.runtimes(),
    queryFn: (): Promise<ProviderRuntimeView[]> => listProviderRuntimes(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function acpMarketCatalogQueryOptions() {
  return queryOptions({
    queryKey: providerKeys.acpMarket(),
    queryFn: (): Promise<AcpMarketCatalogView> => getAcpMarketCatalog(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function accountUsageSourcesQueryOptions() {
  return queryOptions({
    queryKey: providerKeys.usageSources(),
    queryFn: (): Promise<AccountUsageSource[]> => listAccountUsageSources(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
