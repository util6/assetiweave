import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { AssetViewMode } from "../../components/assets/AssetToolbar";
import type { GroupMountMode } from "../../components/groups/GroupExclusiveMountControls";
import type {
  AssetSortBy,
  AssetSortDirection,
} from "../../hooks/catalog/useAssetFilter";
import type { AppKind, AssetKind, SourceKind } from "../../types";

export type SourceViewMode = "list" | "columns";
export type SourceStatusFilter = "enabled" | "disabled" | "issue";
export type SourceSortBy = "priority" | "name" | "asset-count" | "last-scanned";

export type GroupViewMode = "list" | "columns";
export type GroupStatusFilter = "enabled" | "disabled";
export type GroupSortBy = "sort-order" | "name" | "member-count" | "updated";

export type SkillMountViewMode = "list" | "columns";
export type ProfileStatusFilter = "enabled" | "disabled";
export type ProfileSortBy = "name" | "app-kind" | "mounted-count";

export interface CatalogUiSlice {
  viewMode: AssetViewMode;
  kindFilters: AssetKind[];
  sourceFilters: string[];
  sortBy: AssetSortBy;
  sortDirection: AssetSortDirection;
  scrollTop: number;
}

export interface SourcesUiSlice {
  query: string;
  viewMode: SourceViewMode;
  kindFilters: SourceKind[];
  statusFilters: SourceStatusFilter[];
  sortBy: SourceSortBy;
  sortDirection: "asc" | "desc";
  selectedSourceId: string | null;
  expandedSourceIds: string[];
  scrollTop: number;
}

export interface GroupsUiSlice {
  query: string;
  viewMode: GroupViewMode;
  statusFilters: GroupStatusFilter[];
  sortBy: GroupSortBy;
  sortDirection: "asc" | "desc";
  selectedGroupId: string | null;
  expandedGroupIds: string[];
  selectedGroupIds: string[];
  groupMountMode: GroupMountMode;
  scrollTop: number;
}

export interface MountsUiSlice {
  query: string;
  viewMode: SkillMountViewMode;
  appKindFilters: AppKind[];
  statusFilters: ProfileStatusFilter[];
  sortBy: ProfileSortBy;
  sortDirection: "asc" | "desc";
  selectedProfileId: string | null;
  selectedScopeId: string | null;
  expandedProfileIds: string[];
  scrollTop: number;
}

export interface SkillsUiState {
  catalog: CatalogUiSlice;
  sources: SourcesUiSlice;
  groups: GroupsUiSlice;
  mounts: MountsUiSlice;

  updateCatalog(updater: (slice: CatalogUiSlice) => CatalogUiSlice): void;
  updateSources(updater: (slice: SourcesUiSlice) => SourcesUiSlice): void;
  updateGroups(updater: (slice: GroupsUiSlice) => GroupsUiSlice): void;
  updateMounts(updater: (slice: MountsUiSlice) => MountsUiSlice): void;
  setCatalogScrollTop(top: number): void;
  setSourcesScrollTop(top: number): void;
  setGroupsScrollTop(top: number): void;
  setMountsScrollTop(top: number): void;
  reset(): void;
}

function createInitialSkillsUiState() {
  return {
    catalog: {
      viewMode: "list" as AssetViewMode,
      kindFilters: [] as AssetKind[],
      sourceFilters: [] as string[],
      sortBy: "created" as AssetSortBy,
      sortDirection: "desc" as AssetSortDirection,
      scrollTop: 0,
    },
    sources: {
      query: "",
      viewMode: "list" as SourceViewMode,
      kindFilters: [] as SourceKind[],
      statusFilters: [] as SourceStatusFilter[],
      sortBy: "priority" as SourceSortBy,
      sortDirection: "asc" as "asc" | "desc",
      selectedSourceId: null as string | null,
      expandedSourceIds: [] as string[],
      scrollTop: 0,
    },
    groups: {
      query: "",
      viewMode: "list" as GroupViewMode,
      statusFilters: [] as GroupStatusFilter[],
      sortBy: "sort-order" as GroupSortBy,
      sortDirection: "asc" as "asc" | "desc",
      selectedGroupId: null as string | null,
      expandedGroupIds: [] as string[],
      selectedGroupIds: [] as string[],
      groupMountMode: "exclusive" as GroupMountMode,
      scrollTop: 0,
    },
    mounts: {
      query: "",
      viewMode: "list" as SkillMountViewMode,
      appKindFilters: [] as AppKind[],
      statusFilters: [] as ProfileStatusFilter[],
      sortBy: "name" as ProfileSortBy,
      sortDirection: "asc" as "asc" | "desc",
      selectedProfileId: null as string | null,
      selectedScopeId: null as string | null,
      expandedProfileIds: [] as string[],
      scrollTop: 0,
    },
  };
}

export const useSkillsUiStore: UseBoundStore<StoreApi<SkillsUiState>> =
  create<SkillsUiState>()((set) => ({
    ...createInitialSkillsUiState(),
    updateCatalog: (updater) =>
      set((state) => {
        const next = updater(state.catalog);
        return next === state.catalog ? state : { catalog: next };
      }),
    updateSources: (updater) =>
      set((state) => {
        const next = updater(state.sources);
        return next === state.sources ? state : { sources: next };
      }),
    updateGroups: (updater) =>
      set((state) => {
        const next = updater(state.groups);
        return next === state.groups ? state : { groups: next };
      }),
    updateMounts: (updater) =>
      set((state) => {
        const next = updater(state.mounts);
        return next === state.mounts ? state : { mounts: next };
      }),
    setCatalogScrollTop: (scrollTop) =>
      set((state) =>
        state.catalog.scrollTop === scrollTop
          ? state
          : { catalog: { ...state.catalog, scrollTop } },
      ),
    setSourcesScrollTop: (scrollTop) =>
      set((state) =>
        state.sources.scrollTop === scrollTop
          ? state
          : { sources: { ...state.sources, scrollTop } },
      ),
    setGroupsScrollTop: (scrollTop) =>
      set((state) =>
        state.groups.scrollTop === scrollTop
          ? state
          : { groups: { ...state.groups, scrollTop } },
      ),
    setMountsScrollTop: (scrollTop) =>
      set((state) =>
        state.mounts.scrollTop === scrollTop
          ? state
          : { mounts: { ...state.mounts, scrollTop } },
      ),
    reset: () => set(createInitialSkillsUiState()),
  }));
