import { queryOptions } from "@tanstack/react-query";
import {
  getNavigationModel,
  getOverview,
  getSkillInvocationStats,
  listSkillLocalPathRemappings,
  listAppShortcutSettings,
  listAssetMountStatuses,
  listAssets,
  listProfiles,
  listSkillGroups,
  listSkillSources,
  listSourceAssets,
  listSources,
} from "../../services/catalog";
import type { AssetKind } from "../../types";
import { LOCAL_GC_TIME_MS, LOCAL_READ_STALE_TIME_MS } from "./cachePolicy";
import { conversationKeys } from "./conversationQueries";

export const catalogKeys = {
  root: () => ["catalog"] as const,
  assetsPrefix: () => [...catalogKeys.root(), "assets"] as const,
  assets: (kind?: AssetKind) =>
    [...catalogKeys.root(), "assets", kind ?? "all"] as const,

  sources: () => [...catalogKeys.root(), "sources"] as const,
  profiles: () => [...catalogKeys.root(), "profiles"] as const,
  overview: () => [...catalogKeys.root(), "overview"] as const,
  shortcuts: () => [...catalogKeys.root(), "shortcuts"] as const,
  mountStatuses: () => [...catalogKeys.root(), "mountStatuses"] as const,
  navigation: () => [...catalogKeys.root(), "navigation"] as const,
  groups: () => [...catalogKeys.root(), "groups"] as const,
  skillSources: () => [...catalogKeys.root(), "skillSources"] as const,
  skillAssets: () => [...catalogKeys.root(), "skillAssets"] as const,
  skillLocalPathRemappings: () =>
    [...catalogKeys.root(), "skill-local-path-remappings"] as const,
};

export function assetsQueryOptions(kind?: AssetKind) {
  return queryOptions({
    queryKey: catalogKeys.assets(kind),
    queryFn: () => listAssets(kind),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function sourcesQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.sources(),
    queryFn: () => listSources(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function profilesQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.profiles(),
    queryFn: () => listProfiles(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function overviewQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.overview(),
    queryFn: () => getOverview(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function shortcutsQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.shortcuts(),
    queryFn: () => listAppShortcutSettings(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function mountStatusesQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.mountStatuses(),
    queryFn: () => listAssetMountStatuses(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function navigationQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.navigation(),
    queryFn: () => getNavigationModel(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function groupsQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.groups(),
    queryFn: () => listSkillGroups(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function skillSourcesQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.skillSources(),
    queryFn: () => listSkillSources(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function skillAssetsQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.skillAssets(),
    queryFn: () => listSourceAssets("skill"),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function skillInvocationStatsQueryOptions() {
  return queryOptions({
    queryKey: conversationKeys.skillInvocationStats(),
    queryFn: () => getSkillInvocationStats(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}

export function skillLocalPathRemappingsQueryOptions() {
  return queryOptions({
    queryKey: catalogKeys.skillLocalPathRemappings(),
    queryFn: () => listSkillLocalPathRemappings(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: LOCAL_READ_STALE_TIME_MS,
  });
}
