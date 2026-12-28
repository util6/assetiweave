import clsx from "clsx";
import { useSkillBackup } from "../../app/backgroundTasks/SkillBackupProvider";
import { notify } from "../../store/notifications/notificationStore";
import {
  ArrowDownWideNarrow,
  ChevronDown,
  ChevronRight,
  Columns3,
  Layers3,
  LayoutList,
  Pencil,
  Power,
  Plus,
  RefreshCw,
  Settings,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  catalogKeys,
  groupsQueryOptions,
} from "../../app/query/catalogQueries";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { useSkillsUiStore } from "../../store/ui/skillsUiStore";
import { AssetRow } from "../../components/assets/AssetRow";
import { AssetToolbar } from "../../components/assets/AssetToolbar";
import { ConfirmDialog } from "../../components/common/ConfirmDialog";
import {
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
} from "../../components/common/DataToolbar";
import { PageMetrics } from "../../components/common/PageMetrics";
import {
  PrimaryScrollRestorer,
  RenderSafeScrollSurface,
} from "../../components/common/rendering";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { GroupBulkMountControls } from "../../components/groups/GroupBulkMountControls";
import {
  GroupAvatar,
  GroupColumnView,
  summarizeRules,
} from "../../components/groups/GroupColumnView";
import {
  GroupExclusiveMountControls,
  type GroupMountMode,
} from "../../components/groups/GroupExclusiveMountControls";
import { Badge } from "../../components/foundation/Badge";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AppSkeleton } from "../../components/foundation/skeleton";
import { TruncatedText } from "../../components/foundation/TruncatedText";
import { SkillGroupCreateDialog } from "../../components/groups/SkillGroupCreateDialog";
import { SkillGroupExclusiveMountDialog } from "../../components/groups/SkillGroupExclusiveMountDialog";
import { SkillGroupEditDialog } from "../../components/groups/SkillGroupEditDialog";
import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import {
  createSkillGroup,
  deleteSkillGroup,
  setSkillGroupManualMembers,
  updateSkillGroup,
} from "../../services/catalog";
import type {
  AppShortcut,
  Asset,
  AssetGroup,
  AssetGroupDetail,
  AssetGroupInput,
  AssetMountStatus,
  SkillGroupExclusiveMountPreview,
  Source,
  TargetProfile,
} from "../../types";
import { groupMountStatusesByAssetId } from "../../utils/mountState";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import {
  enabledGroupIds,
  groupMemberAssetIds,
  shouldShowGroupExclusiveMountControls,
  toggleEnabledGroupSelection,
} from "../../utils/skillGroups";

interface SkillGroupsPageProps {
  appShortcuts: AppShortcut[];
  assetMountStatuses: AssetMountStatus[];
  assets: Asset[];
  expandedAssetIds: Set<string>;
  onManualOpen: () => void;
  onOpenSettings: () => void;
  onReady?: () => void;
  onApplyGroupExclusiveMount: (
    groupIds: string[],
    profileId: string,
  ) => Promise<void>;
  onPreviewGroupExclusiveMount: (
    groupIds: string[],
    profileId: string,
  ) => Promise<SkillGroupExclusiveMountPreview>;
  onRefreshMountStatus: () => Promise<void>;
  onRevealPath: (path: string) => void;
  onSetGroupMountProfile: (
    groupId: string,
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleAsset: (assetId: string) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  refreshingMountStatus: boolean;
  sources: Source[];
}

type GroupViewMode = "list" | "columns";
type GroupStatusFilter = "enabled" | "disabled";
type GroupSortBy = "sort-order" | "name" | "member-count" | "updated";

export function SkillGroupsPage({
  appShortcuts,
  assetMountStatuses,
  assets,
  expandedAssetIds,
  onManualOpen,
  onOpenSettings,
  onReady,
  onApplyGroupExclusiveMount,
  onPreviewGroupExclusiveMount,
  onRefreshMountStatus,
  onRevealPath,
  onSetGroupMountProfile,
  onSetSkillMountProfiles,
  onToggleAsset,
  onToggleMount,
  profiles,
  refreshingMountStatus,
  sources,
}: SkillGroupsPageProps) {
  const { t } = useI18n();
  const { startBackup, task: backupTask } = useSkillBackup();
  const queryClient = useQueryClient();
  const groupsQuery = useQuery(groupsQueryOptions());
  const groups = groupsQuery.data ?? [];

  const setGroups = (
    updater:
      | AssetGroupDetail[]
      | ((current: AssetGroupDetail[]) => AssetGroupDetail[]),
  ) => {
    queryClient.setQueryData<AssetGroupDetail[]>(
      catalogKeys.groups(),
      typeof updater === "function"
        ? (current = []) =>
            (updater as (c: AssetGroupDetail[]) => AssetGroupDetail[])(current)
        : updater,
    );
  };
  const expandedGroupIdList = useSkillsUiStore(
    (state) => state.groups.expandedGroupIds,
  );
  const selectedGroupId = useSkillsUiStore(
    (state) => state.groups.selectedGroupId,
  );
  const groupQuery = useSkillsUiStore((state) => state.groups.query);
  const viewMode = useSkillsUiStore((state) => state.groups.viewMode);
  const statusFilters = useSkillsUiStore((state) => state.groups.statusFilters);
  const sortBy = useSkillsUiStore((state) => state.groups.sortBy);
  const sortDirection = useSkillsUiStore((state) => state.groups.sortDirection);
  const selectedGroupIdList = useSkillsUiStore(
    (state) => state.groups.selectedGroupIds,
  );
  const groupMountMode = useSkillsUiStore(
    (state) => state.groups.groupMountMode,
  );
  const updateGroups = useSkillsUiStore((state) => state.updateGroups);
  const setGroupsScrollTop = useSkillsUiStore(
    (state) => state.setGroupsScrollTop,
  );
  const [initialScrollTop] = useState(
    () => useSkillsUiStore.getState().groups.scrollTop,
  );
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const reportScrollTop = useRafScrollReporter(setGroupsScrollTop);

  const expandedGroupIds = useMemo(
    () => new Set(expandedGroupIdList),
    [expandedGroupIdList],
  );
  const selectedGroupIds = useMemo(
    () => new Set(selectedGroupIdList),
    [selectedGroupIdList],
  );
  const setExpandedGroupIds = (
    next: Set<string> | ((current: Set<string>) => Set<string>),
  ) =>
    updateGroups((slice) => {
      const currentSet = new Set(slice.expandedGroupIds);
      const resolved = typeof next === "function" ? next(currentSet) : next;
      if (resolved === currentSet) return slice;
      return { ...slice, expandedGroupIds: [...resolved] };
    });
  const setSelectedGroupId = (
    nextId: string | null | ((current: string | null) => string | null),
  ) =>
    updateGroups((slice) => {
      const resolved =
        typeof nextId === "function" ? nextId(slice.selectedGroupId) : nextId;
      return resolved === slice.selectedGroupId
        ? slice
        : { ...slice, selectedGroupId: resolved };
    });
  const setGroupQuery = (nextQuery: string) =>
    updateGroups((slice) => ({ ...slice, query: nextQuery }));
  const setViewMode = (nextMode: GroupViewMode) =>
    updateGroups((slice) => ({ ...slice, viewMode: nextMode }));
  const setStatusFilters = (
    next:
      | GroupStatusFilter[]
      | ((current: GroupStatusFilter[]) => GroupStatusFilter[]),
  ) =>
    updateGroups((slice) => ({
      ...slice,
      statusFilters:
        typeof next === "function" ? next(slice.statusFilters) : next,
    }));
  const setSortBy = (nextSort: GroupSortBy) =>
    updateGroups((slice) => ({ ...slice, sortBy: nextSort }));
  const setSortDirection = (
    next: ("asc" | "desc") | ((current: "asc" | "desc") => "asc" | "desc"),
  ) =>
    updateGroups((slice) => ({
      ...slice,
      sortDirection:
        typeof next === "function" ? next(slice.sortDirection) : next,
    }));
  const setSelectedGroupIds = (
    next: Set<string> | ((current: Set<string>) => Set<string>),
  ) =>
    updateGroups((slice) => {
      const currentSet = new Set(slice.selectedGroupIds);
      const resolved = typeof next === "function" ? next(currentSet) : next;
      if (resolved === currentSet) return slice;
      return { ...slice, selectedGroupIds: [...resolved] };
    });
  const setGroupMountMode = (mode: GroupMountMode) =>
    updateGroups((slice) => ({ ...slice, groupMountMode: mode }));
  const [createDialogOpen, setCreateDialogOpen] = useState(false);
  const [editingGroup, setEditingGroup] = useState<AssetGroupDetail | null>(
    null,
  );
  const [deletingGroup, setDeletingGroup] = useState<AssetGroupDetail | null>(
    null,
  );
  const [mountingGroupId, setMountingGroupId] = useState<string | null>(null);
  const [exclusivePreview, setExclusivePreview] =
    useState<SkillGroupExclusiveMountPreview | null>(null);
  const [exclusiveShortcut, setExclusiveShortcut] =
    useState<AppShortcut | null>(null);
  const [exclusiveBusy, setExclusiveBusy] = useState(false);
  const [busy, setBusy] = useState(false);
  const loading = groupsQuery.isLoading;

  const skillAssetsById = useMemo(() => {
    return new Map(
      assets
        .filter((asset) => asset.kind === "skill")
        .map((asset) => [asset.id, asset]),
    );
  }, [assets]);
  const sourceById = useMemo(
    () => new Map(sources.map((source) => [source.id, source])),
    [sources],
  );
  const mountStatusesByAssetId = useMemo(
    () => groupMountStatusesByAssetId(assetMountStatuses),
    [assetMountStatuses],
  );
  const memberTotal = useMemo(
    () =>
      groups.reduce(
        (total, detail) => total + groupMemberAssetIds(detail).length,
        0,
      ),
    [groups],
  );
  const selectedGroupDetails = useMemo(
    () =>
      groups.filter(
        (detail) =>
          detail.group.enabled && selectedGroupIds.has(detail.group.id),
      ),
    [groups, selectedGroupIds],
  );
  const selectedExclusiveSkillIds = useMemo(() => {
    const assetIds = new Set<string>();
    for (const detail of selectedGroupDetails) {
      for (const assetId of groupMemberAssetIds(detail)) {
        if (skillAssetsById.has(assetId)) {
          assetIds.add(assetId);
        }
      }
    }
    return [...assetIds];
  }, [selectedGroupDetails, skillAssetsById]);
  const selectedExclusiveGroupIds = useMemo(
    () => selectedGroupDetails.map((detail) => detail.group.id),
    [selectedGroupDetails],
  );
  useEffect(() => {
    if (!loading) {
      onReady?.();
    }
  }, [loading]);

  useEffect(() => {
    setSelectedGroupIds((current) => {
      const enabledGroupIds = new Set(
        groups
          .filter((detail) => detail.group.enabled)
          .map((detail) => detail.group.id),
      );
      const next = new Set(
        [...current].filter((groupId) => enabledGroupIds.has(groupId)),
      );
      return next.size === current.size ? current : next;
    });
  }, [groups]);

  const filteredGroups = useMemo(() => {
    const normalizedQuery = groupQuery.trim().toLowerCase();
    return filterAndSortGroups({
      groups,
      query: normalizedQuery,
      skillAssetsById,
      sortBy,
      sortDirection,
      statusFilters,
    });
  }, [
    groupQuery,
    groups,
    skillAssetsById,
    sortBy,
    sortDirection,
    statusFilters,
  ]);
  const groupStatusOptions = useMemo(
    () => [
      {
        label: t("toolbar.filter.enabled", {
          count: groups.filter((detail) => detail.group.enabled).length,
        }),
        value: "enabled" as const,
      },
      {
        label: t("toolbar.filter.disabled", {
          count: groups.filter((detail) => !detail.group.enabled).length,
        }),
        value: "disabled" as const,
      },
    ],
    [groups, t],
  );
  const selectableFilteredGroupIds = useMemo(
    () => enabledGroupIds(filteredGroups),
    [filteredGroups],
  );
  const allFilteredGroupsSelected = useMemo(
    () =>
      selectableFilteredGroupIds.length > 0 &&
      selectableFilteredGroupIds.every((groupId) =>
        selectedGroupIds.has(groupId),
      ),
    [selectableFilteredGroupIds, selectedGroupIds],
  );
  const partiallySelectedFilteredGroups = useMemo(
    () =>
      selectableFilteredGroupIds.some((groupId) =>
        selectedGroupIds.has(groupId),
      ) && !allFilteredGroupsSelected,
    [allFilteredGroupsSelected, selectableFilteredGroupIds, selectedGroupIds],
  );
  const selectedColumnGroup = useMemo(
    () =>
      filteredGroups.find((detail) => detail.group.id === selectedGroupId) ??
      filteredGroups[0] ??
      null,
    [filteredGroups, selectedGroupId],
  );

  async function handleCreateGroup(input: AssetGroupInput, assetIds: string[]) {
    setBusy(true);
    try {
      const createdDetail = await createSkillGroup(input);
      const detail =
        assetIds.length > 0
          ? await setSkillGroupManualMembers(createdDetail.group.id, assetIds)
          : createdDetail;
      setGroups((current) => upsertGroupDetail(current, detail));
      setSelectedGroupId(detail.group.id);
      setExpandedGroupIds((current) => {
        const next = new Set(current);
        next.add(detail.group.id);
        return next;
      });
      setCreateDialogOpen(false);
    } catch (createError) {
      notify.error(errorMessage(createError));
    } finally {
      setBusy(false);
    }
  }

  async function handleUpdateGroup(
    group: AssetGroup,
    manualAssetIds: string[],
  ) {
    setBusy(true);
    try {
      await updateSkillGroup(group);
      const detail = await setSkillGroupManualMembers(group.id, manualAssetIds);
      setGroups((current) => upsertGroupDetail(current, detail));
      await queryClient.invalidateQueries({
        queryKey: catalogKeys.mountStatuses(),
      });
      setSelectedGroupId(group.id);
      setExpandedGroupIds((current) => {
        const next = new Set(current);
        next.add(group.id);
        return next;
      });
      setEditingGroup(null);
    } catch (updateError) {
      notify.error(errorMessage(updateError));
    } finally {
      setBusy(false);
    }
  }

  async function handleBackupEditingGroupAssets(assetIds: string[]) {
    if (assetIds.length === 0) {
      return;
    }

    try {
      await startBackup(assetIds);
    } catch (backupError) {
      notify.error(errorMessage(backupError));
    }
  }

  async function handleDeleteGroup(detail: AssetGroupDetail) {
    setBusy(true);
    try {
      await deleteSkillGroup(detail.group.id);
      setGroups((current) =>
        current.filter((candidate) => candidate.group.id !== detail.group.id),
      );
      setSelectedGroupId((current) =>
        current === detail.group.id ? null : current,
      );
      setExpandedGroupIds((current) => {
        const next = new Set(current);
        next.delete(detail.group.id);
        return next;
      });
      setDeletingGroup(null);
    } catch (deleteError) {
      notify.error(errorMessage(deleteError));
    } finally {
      setBusy(false);
    }
  }

  function toggleGroupExpanded(groupId: string) {
    setExpandedGroupIds((current) => {
      const next = new Set(current);
      if (next.has(groupId)) {
        next.delete(groupId);
      } else {
        next.add(groupId);
      }
      return next;
    });
  }

  function toggleGroupSelected(detail: AssetGroupDetail) {
    if (!detail.group.enabled) {
      return;
    }

    setSelectedGroupIds((current) => {
      const next = new Set(current);
      if (next.has(detail.group.id)) {
        next.delete(detail.group.id);
      } else {
        next.add(detail.group.id);
      }
      return next;
    });
  }

  async function handlePreviewExclusiveMount(shortcut: AppShortcut) {
    if (selectedExclusiveGroupIds.length === 0) {
      return;
    }

    setExclusiveBusy(true);
    try {
      const preview =
        groupMountMode === "exclusive"
          ? await onPreviewGroupExclusiveMount(
              selectedExclusiveGroupIds,
              shortcut.profileId,
            )
          : buildAdditiveMountPreview(shortcut.profileId);
      setExclusivePreview(preview);
      setExclusiveShortcut(shortcut);
    } catch (previewError) {
      notify.error(errorMessage(previewError));
    } finally {
      setExclusiveBusy(false);
    }
  }

  async function handleApplyExclusiveMount() {
    if (!exclusivePreview) {
      return;
    }

    setExclusiveBusy(true);
    try {
      if (groupMountMode === "exclusive") {
        await onApplyGroupExclusiveMount(
          exclusivePreview.group_ids,
          exclusivePreview.profile_id,
        );
      } else {
        await onSetSkillMountProfiles(
          exclusivePreview.mount.map((item) => item.asset_id),
          exclusivePreview.profile_id,
          true,
        );
      }
      setSelectedGroupIds(new Set());
      setExclusivePreview(null);
      setExclusiveShortcut(null);
    } finally {
      setExclusiveBusy(false);
    }
  }

  function toggleAllFilteredGroups() {
    setSelectedGroupIds((current) =>
      toggleEnabledGroupSelection(current, filteredGroups),
    );
  }

  function buildAdditiveMountPreview(
    profileId: string,
  ): SkillGroupExclusiveMountPreview {
    const keep: SkillGroupExclusiveMountPreview["keep"] = [];
    const mount: SkillGroupExclusiveMountPreview["mount"] = [];
    const skipped: SkillGroupExclusiveMountPreview["skipped"] = [];

    for (const assetId of selectedExclusiveSkillIds) {
      const asset = skillAssetsById.get(assetId);
      if (!asset) {
        continue;
      }

      const source = sourceById.get(asset.source_id);
      const status = (mountStatusesByAssetId.get(asset.id) ?? []).find(
        (candidate) => candidate.profile_id === profileId,
      );
      if (isDirectMountBlockedSource(source)) {
        skipped.push({
          asset_id: asset.id,
          name: asset.name,
          reason: t("mount.blockedAppSource"),
        });
      } else if (status?.state === "mounted") {
        keep.push({ asset_id: asset.id, name: asset.name });
      } else if (status?.state === "conflict" || status?.state === "broken") {
        skipped.push({
          asset_id: asset.id,
          name: asset.name,
          reason: t(`mount.status.${status.state}` as TranslationKey),
        });
      } else {
        mount.push({ asset_id: asset.id, name: asset.name });
      }
    }

    keep.sort(compareMountItems);
    mount.sort(compareMountItems);
    skipped.sort(compareMountItems);

    return {
      profile_id: profileId,
      group_ids: selectedExclusiveGroupIds,
      selected_skill_ids: [...selectedExclusiveSkillIds].sort(),
      keep,
      mount,
      unmount: [],
      skipped,
      keep_count: keep.length,
      mount_count: mount.length,
      unmount_count: 0,
      skipped_count: skipped.length,
    };
  }

  async function handleSetGroupMountProfile(
    detail: AssetGroupDetail,
    groupAssets: Asset[],
    profileId: string,
    enabled: boolean,
  ) {
    const assetIds = groupAssets
      .filter((asset) => asset.kind === "skill")
      .map((asset) => asset.id);
    if (assetIds.length === 0) {
      return;
    }

    setMountingGroupId(detail.group.id);
    try {
      await onSetGroupMountProfile(
        detail.group.id,
        assetIds,
        profileId,
        enabled,
      );
    } finally {
      setMountingGroupId(null);
    }
  }

  return (
    <WorkspacePageShell
      header={
        <PageHeader
          actions={
            <PageMetrics
              metrics={[
                { label: t("group.metric.groups"), value: groups.length },
                { label: t("group.metric.members"), value: memberTotal },
              ]}
            />
          }
          eyebrow={t("group.page.subtitle")}
          icon={<Layers3 size={21} />}
          title={t("group.page.title")}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      }
      toolbar={
        <>
          <AssetToolbar
            actionGroups={[
              [
                {
                  disabled: busy || refreshingMountStatus,
                  icon: <RefreshCw size={17} />,
                  label: t("toolbar.refreshMountStatus"),
                  onClick: () => void onRefreshMountStatus(),
                  role: "direct",
                },
              ],
              [
                {
                  icon: <Settings size={17} />,
                  label: t("toolbar.settings"),
                  onClick: onOpenSettings,
                  role: "dialog",
                },
              ],
              [
                {
                  disabled: busy,
                  icon: <Plus size={17} />,
                  label: t("group.action.create"),
                  onClick: () => setCreateDialogOpen(true),
                  primary: true,
                  role: "primary",
                  text: t("group.action.create"),
                },
              ],
            ]}
            ariaLabel={t("group.page.title")}
            filterItems={[
              {
                id: "status",
                activeCount: statusFilters.length,
                overflowPriority: 10,
                render: () => (
                  <ToolbarMultiSelectDropdown
                    allLabel={t("toolbar.filter.statusAll", {
                      count: groups.length,
                    })}
                    ariaLabel={t("group.toolbar.statusFilter")}
                    clearLabel={t("toolbar.filter.clear")}
                    emptyLabel={t("toolbar.filter.empty")}
                    icon={<Power size={15} />}
                    label={t("group.toolbar.statusFilter")}
                    onClear={() => setStatusFilters([])}
                    onToggleValue={(value) =>
                      setStatusFilters((current) =>
                        toggleFilterValue(current, value),
                      )
                    }
                    options={groupStatusOptions}
                    selectedValues={statusFilters}
                  />
                ),
              },
              {
                id: "sort",
                overflowGroup: "sort",
                overflowPriority: 30,
                render: () => (
                  <ToolbarSingleSelectDropdown
                    ariaLabel={t("toolbar.sort.label")}
                    icon={<ArrowDownWideNarrow size={15} />}
                    onChange={setSortBy}
                    options={[
                      {
                        label: t("group.toolbar.sort.sortOrder"),
                        value: "sort-order",
                      },
                      { label: t("toolbar.sort.name"), value: "name" },
                      {
                        label: t("group.toolbar.sort.memberCount"),
                        value: "member-count",
                      },
                      {
                        label: t("group.toolbar.sort.updated"),
                        value: "updated",
                      },
                    ]}
                    value={sortBy}
                  />
                ),
              },
              {
                id: "sort-direction",
                overflowGroup: "sort",
                overflowPriority: 30,
                render: () => (
                  <ToolbarSortDirectionButton
                    direction={sortDirection}
                    label={t("toolbar.sort.direction.label")}
                    onClick={() =>
                      setSortDirection((current) =>
                        current === "desc" ? "asc" : "desc",
                      )
                    }
                    title={t(
                      sortDirection === "desc"
                        ? "toolbar.sort.direction.descTitle"
                        : "toolbar.sort.direction.ascTitle",
                    )}
                  />
                ),
              },
            ]}
            onQueryChange={setGroupQuery}
            onViewModeChange={setViewMode}
            query={groupQuery}
            searchPlaceholder={t("group.search.groups")}
            searchSubmitLabel={t("group.search.submitGroups")}
            sticky
            stickyBleed
            viewAriaLabel={t("toolbar.view.aria")}
            viewMode={viewMode}
            viewOptions={[
              {
                icon: <LayoutList size={17} />,
                label: t("toolbar.view.list"),
                value: "list",
              },
              {
                icon: <Columns3 size={17} />,
                label: t("toolbar.view.columns"),
                value: "columns",
              },
            ]}
          />

          {shouldShowGroupExclusiveMountControls(
            selectedGroupDetails.length,
          ) && (
            <GroupExclusiveMountControls
              allSelected={allFilteredGroupsSelected}
              appShortcuts={appShortcuts}
              busy={busy || exclusiveBusy || mountingGroupId !== null}
              mode={groupMountMode}
              onModeChange={setGroupMountMode}
              onPreviewProfile={handlePreviewExclusiveMount}
              onToggleAll={toggleAllFilteredGroups}
              partiallySelected={partiallySelectedFilteredGroups}
              profiles={profiles}
              selectableGroupCount={selectableFilteredGroupIds.length}
              selectedGroupCount={selectedGroupDetails.length}
              selectedSkillCount={selectedExclusiveSkillIds.length}
            />
          )}
        </>
      }
    >
      {!loading &&
      filteredGroups.length > 0 &&
      viewMode === "columns" &&
      selectedColumnGroup ? (
        <GroupColumnView
          appShortcuts={appShortcuts}
          busy={busy || mountingGroupId !== null}
          groups={filteredGroups}
          mountStatusesByAssetId={mountStatusesByAssetId}
          onAssetReveal={onRevealPath}
          onDelete={setDeletingGroup}
          onEdit={setEditingGroup}
          onSelectGroup={setSelectedGroupId}
          onToggleGroupSelected={toggleGroupSelected}
          onSetGroupMountProfile={(detail, groupAssets, profileId, enabled) =>
            void handleSetGroupMountProfile(
              detail,
              groupAssets,
              profileId,
              enabled,
            )
          }
          onToggleMount={onToggleMount}
          profiles={profiles}
          selectedGroup={selectedColumnGroup}
          selectedGroupAssets={resolveGroupAssets(
            selectedColumnGroup,
            skillAssetsById,
          )}
          selectedGroupIds={selectedGroupIds}
          sourceById={sourceById}
        />
      ) : (
        <>
          <PrimaryScrollRestorer
            ready={!loading && filteredGroups.length > 0}
            resetKey={`groups-${viewMode}`}
            scrollElementRef={scrollRef}
            targetScrollTop={initialScrollTop}
          />
          <RenderSafeScrollSurface
            aria-label={t("group.page.title")}
            className="min-h-0 flex-1"
            onScroll={(event) => reportScrollTop(event.currentTarget.scrollTop)}
            ref={scrollRef}
            scrollRole="primary"
            tabIndex={0}
          >
            {loading ? (
              <AppSkeleton
                label={t("common.loading")}
                layout="columns"
                layoutProps={{ columns: 3 }}
                scope="content"
              />
            ) : filteredGroups.length === 0 ? (
              <div className="ui-empty-surface px-4 py-10 text-center text-body-md text-on-surface-variant">
                {t("group.empty")}
              </div>
            ) : (
              <div
                aria-label={t("group.page.title")}
                className="ui-list-surface"
              >
                {filteredGroups.map((detail) => {
                  const groupAssets = resolveGroupAssets(
                    detail,
                    skillAssetsById,
                  );
                  return (
                    <GroupRow
                      appShortcuts={appShortcuts}
                      assets={groupAssets}
                      busy={busy || mountingGroupId !== null}
                      expanded={expandedGroupIds.has(detail.group.id)}
                      expandedAssetIds={expandedAssetIds}
                      key={detail.group.id}
                      mountStatusesByAssetId={mountStatusesByAssetId}
                      onAssetReveal={onRevealPath}
                      onDelete={() => setDeletingGroup(detail)}
                      onEdit={() => setEditingGroup(detail)}
                      onToggleSelected={() => toggleGroupSelected(detail)}
                      onSetGroupMountProfile={(profileId, enabled) =>
                        void handleSetGroupMountProfile(
                          detail,
                          groupAssets,
                          profileId,
                          enabled,
                        )
                      }
                      onToggleAsset={onToggleAsset}
                      onToggleExpanded={() =>
                        toggleGroupExpanded(detail.group.id)
                      }
                      onToggleMount={onToggleMount}
                      profiles={profiles}
                      selected={selectedGroupIds.has(detail.group.id)}
                      sourceById={sourceById}
                      detail={detail}
                    />
                  );
                })}
              </div>
            )}
          </RenderSafeScrollSurface>
        </>
      )}

      <SkillGroupCreateDialog
        assets={assets}
        busy={busy}
        nextSortOrder={groups.length * 10}
        onClose={() => setCreateDialogOpen(false)}
        onSubmit={handleCreateGroup}
        open={createDialogOpen}
      />
      <SkillGroupEditDialog
        assets={assets}
        backupTask={backupTask}
        busy={busy}
        detail={editingGroup}
        onBackup={handleBackupEditingGroupAssets}
        onClose={() => setEditingGroup(null)}
        onSubmit={handleUpdateGroup}
      />
      <SkillGroupExclusiveMountDialog
        busy={exclusiveBusy}
        onClose={() => {
          if (!exclusiveBusy) {
            setExclusivePreview(null);
            setExclusiveShortcut(null);
          }
        }}
        onConfirm={handleApplyExclusiveMount}
        mode={groupMountMode}
        preview={exclusivePreview}
        shortcut={exclusiveShortcut}
      />
      <ConfirmDialog
        busy={busy}
        confirmLabel={t("common.delete")}
        message={
          deletingGroup
            ? t("group.deleteDialog.message", {
                name: deletingGroup.group.name,
              })
            : ""
        }
        onClose={() => setDeletingGroup(null)}
        onConfirm={() => deletingGroup && void handleDeleteGroup(deletingGroup)}
        open={Boolean(deletingGroup)}
        title={t("group.deleteDialog.title")}
        tone="danger"
      >
        <div className="rounded-xl border border-theme-card-border bg-theme-card/65 p-3 text-body-sm text-on-surface-variant">
          {t("group.deleteDialog.detail")}
        </div>
      </ConfirmDialog>
    </WorkspacePageShell>
  );
}

function GroupRow({
  appShortcuts,
  assets,
  busy,
  detail,
  expanded,
  expandedAssetIds,
  mountStatusesByAssetId,
  onAssetReveal,
  onDelete,
  onEdit,
  onSetGroupMountProfile,
  onToggleAsset,
  onToggleExpanded,
  onToggleMount,
  onToggleSelected,
  profiles,
  selected,
  sourceById,
}: {
  appShortcuts: AppShortcut[];
  assets: Asset[];
  busy: boolean;
  detail: AssetGroupDetail;
  expanded: boolean;
  expandedAssetIds: Set<string>;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onAssetReveal: (path: string) => void;
  onDelete: () => void;
  onEdit: () => void;
  onSetGroupMountProfile: (profileId: string, enabled: boolean) => void;
  onToggleAsset: (assetId: string) => void;
  onToggleExpanded: () => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  onToggleSelected: () => void;
  profiles: TargetProfile[];
  selected: boolean;
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();
  const ruleSummary = summarizeRules(detail, sourceById, t);

  return (
    <article className="ui-list-row" data-expanded={expanded}>
      <div className="grid min-h-20 grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-4 px-4 py-3.5 hover:bg-theme-card-header/70 max-[760px]:grid-cols-[auto_minmax(0,1fr)]">
        <input
          aria-label={t("group.exclusive.selectGroup", {
            name: detail.group.name,
          })}
          checked={selected}
          className="size-4 rounded border-theme-control-border accent-primary disabled:cursor-not-allowed disabled:opacity-40"
          disabled={busy || !detail.group.enabled}
          onChange={onToggleSelected}
          type="checkbox"
        />
        <div className="flex min-w-0 items-start gap-3">
          <GroupAvatar
            color={detail.group.color}
            displayIcon={detail.group.display_icon}
            enabled={detail.group.enabled}
            iconSvg={detail.group.icon_svg}
          />
          <div className="min-w-0">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <TruncatedText
                as="h3"
                className="font-mono text-code-md text-on-surface"
              >
                {detail.group.name}
              </TruncatedText>
              <Badge tone="neutral">
                {t("group.memberCount", { count: assets.length })}
              </Badge>
              {!detail.group.enabled && (
                <Badge emphasis="subtle" tone="neutral">
                  {t("group.disabled")}
                </Badge>
              )}
            </div>
            <TruncatedText
              as="p"
              className="mt-2 text-body-sm text-on-surface-variant"
              lines={1}
            >
              {detail.group.description || ruleSummary}
            </TruncatedText>
          </div>
        </div>

        <div className="flex items-start gap-3 max-[1180px]:flex-col max-[1180px]:items-end max-[760px]:col-span-2 max-[760px]:ml-8 max-[760px]:items-start">
          <GroupBulkMountControls
            appShortcuts={appShortcuts}
            assets={assets}
            busy={busy}
            detail={detail}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onSetGroupMountProfile={onSetGroupMountProfile}
            profiles={profiles}
          />
          <div className="flex items-start gap-1.5">
            <GroupIconButton
              disabled={busy}
              label={t("group.action.edit")}
              onClick={onEdit}
            >
              <Pencil size={16} />
            </GroupIconButton>
            <GroupIconButton
              disabled={busy}
              label={t("group.action.delete")}
              onClick={onDelete}
              danger
            >
              <Trash2 size={16} />
            </GroupIconButton>
            <GroupIconButton
              label={t(
                expanded ? "group.action.collapse" : "group.action.expand",
              )}
              onClick={onToggleExpanded}
            >
              {expanded ? (
                <ChevronDown size={17} />
              ) : (
                <ChevronRight size={17} />
              )}
            </GroupIconButton>
          </div>
        </div>
      </div>

      {expanded && (
        <div className="ui-list-row-detail py-2 pl-4 pr-3">
          <div className="pl-3">
            {assets.length === 0 ? (
              <div className="px-4 py-4 text-body-sm text-on-surface-variant">
                {t("group.emptyMembers")}
              </div>
            ) : (
              <div className="ui-list-surface !gap-2 !p-2">
                {assets.map((asset) => (
                  <AssetRow
                    appShortcuts={appShortcuts}
                    asset={asset}
                    expanded={expandedAssetIds.has(asset.id)}
                    key={asset.id}
                    mountStatuses={mountStatusesByAssetId.get(asset.id) ?? []}
                    onRevealPath={onAssetReveal}
                    onToggleExpanded={() => onToggleAsset(asset.id)}
                    onToggleMount={(profileId) =>
                      onToggleMount(asset.id, profileId)
                    }
                    profiles={profiles}
                    source={sourceById.get(asset.source_id)}
                  />
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </article>
  );
}

function GroupIconButton({
  children,
  danger = false,
  disabled = false,
  label,
  onClick,
}: {
  children: ReactNode;
  danger?: boolean;
  disabled?: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      aria-label={label}
      className={clsx(
        "grid size-8 place-items-center rounded-xl text-on-surface-variant transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary disabled:cursor-not-allowed disabled:opacity-45",
        danger && "hover:text-status-remove",
      )}
      disabled={disabled}
      onClick={onClick}
      title={label}
      type="button"
    >
      {children}
    </button>
  );
}

function resolveGroupAssets(
  detail: AssetGroupDetail,
  assetById: Map<string, Asset>,
) {
  return groupMemberAssetIds(detail).flatMap((assetId) => {
    const asset = assetById.get(assetId);
    return asset ? [asset] : [];
  });
}

function filterAndSortGroups({
  groups,
  query,
  skillAssetsById,
  sortBy,
  sortDirection,
  statusFilters,
}: {
  groups: AssetGroupDetail[];
  query: string;
  skillAssetsById: Map<string, Asset>;
  sortBy: GroupSortBy;
  sortDirection: "asc" | "desc";
  statusFilters: GroupStatusFilter[];
}) {
  const statusSet = new Set(statusFilters);

  return groups
    .filter((detail) => {
      if (
        statusSet.size > 0 &&
        !(
          (statusSet.has("enabled") && detail.group.enabled) ||
          (statusSet.has("disabled") && !detail.group.enabled)
        )
      ) {
        return false;
      }
      if (!query) {
        return true;
      }

      const memberNames = resolveGroupAssets(detail, skillAssetsById)
        .map((asset) => asset.name)
        .join(" ");
      return [detail.group.name, detail.group.description ?? "", memberNames]
        .join(" ")
        .toLowerCase()
        .includes(query);
    })
    .sort((left, right) =>
      compareGroups(left, right, sortBy, sortDirection, skillAssetsById),
    );
}

function compareGroups(
  left: AssetGroupDetail,
  right: AssetGroupDetail,
  sortBy: GroupSortBy,
  sortDirection: "asc" | "desc",
  skillAssetsById: Map<string, Asset>,
) {
  const direction = sortDirection === "asc" ? 1 : -1;
  let primary = 0;

  if (sortBy === "name") {
    primary = left.group.name.localeCompare(right.group.name);
  } else if (sortBy === "member-count") {
    primary =
      countResolvedGroupMembers(left, skillAssetsById) -
      countResolvedGroupMembers(right, skillAssetsById);
  } else if (sortBy === "updated") {
    primary = compareOptionalDate(
      left.group.updated_at,
      right.group.updated_at,
    );
  } else {
    primary = left.group.sort_order - right.group.sort_order;
  }

  if (primary !== 0) {
    return primary * direction;
  }

  return (
    left.group.name.localeCompare(right.group.name) ||
    left.group.id.localeCompare(right.group.id)
  );
}

function countResolvedGroupMembers(
  detail: AssetGroupDetail,
  skillAssetsById: Map<string, Asset>,
) {
  return groupMemberAssetIds(detail).filter((assetId) =>
    skillAssetsById.has(assetId),
  ).length;
}

function compareOptionalDate(
  left: string | null | undefined,
  right: string | null | undefined,
) {
  const leftTime = left ? Date.parse(left) : 0;
  const rightTime = right ? Date.parse(right) : 0;
  return leftTime - rightTime;
}

function toggleFilterValue<Value extends string>(
  current: Value[],
  value: Value,
) {
  if (current.includes(value)) {
    return current.filter((item) => item !== value);
  }
  return [...current, value];
}

function upsertGroupDetail(
  groups: AssetGroupDetail[],
  detail: AssetGroupDetail,
) {
  return [
    ...groups.filter((candidate) => candidate.group.id !== detail.group.id),
    detail,
  ].sort((left, right) => {
    const sortOrder = left.group.sort_order - right.group.sort_order;
    return sortOrder === 0
      ? left.group.name.localeCompare(right.group.name)
      : sortOrder;
  });
}

function compareMountItems(
  left: { asset_id: string; name: string },
  right: { asset_id: string; name: string },
) {
  return (
    left.name.localeCompare(right.name) ||
    left.asset_id.localeCompare(right.asset_id)
  );
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
