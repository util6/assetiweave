import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  catalogKeys,
  skillInvocationStatsQueryOptions,
} from "../../app/query/catalogQueries";
import { useOptionalWorkspaceContext } from "../../router/WorkspaceContext";
import {
  PrimaryScrollRestorer,
  RenderSafeScrollSurface,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
  type VirtualizedCollectionHandle,
} from "../../components/common/rendering";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { useSkillsUiStore } from "../../store/ui/skillsUiStore";
import {
  ArrowDownWideNarrow,
  Filter,
  FolderOpen,
  Grid3X3,
  LayoutList,
  RefreshCw,
  Settings,
  Sparkles,
} from "lucide-react";
import { AssetDeleteDialog } from "../../components/assets/AssetDeleteDialog";
import { AssetEditDialog } from "../../components/assets/AssetEditDialog";
import { AssetList } from "../../components/assets/AssetList";
import {
  AssetToolbar,
  type AssetViewMode,
} from "../../components/assets/AssetToolbar";
import {
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
} from "../../components/common/DataToolbar";
import { PageMetrics } from "../../components/common/PageMetrics";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AppSkeleton } from "../../components/foundation/skeleton";
import { useSkillBackup } from "../../app/backgroundTasks/SkillBackupProvider";
import { notify } from "../../store/notifications/notificationStore";
import type { CatalogController } from "../../hooks/catalog/useCatalogController";
import {
  filterAssets,
  type AssetSortBy,
  type AssetSortDirection,
} from "../../hooks/catalog/useAssetFilter";
import { useI18n } from "../../i18n/I18nProvider";
import { assetKindLabel } from "../../i18n/domain";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import {
  deleteAsset,
  listSkillGroups,
  setSkillGroupManualMembers,
  updateAssetDescription,
} from "../../services/catalog";
import type { Asset, AssetGroupDetail } from "../../types";
import type { AssetKind } from "../../types";

export function CatalogPage({
  catalog,
  onManualOpen,
  onOpenSettings,
  onReady,
}: {
  catalog: CatalogController;
  onManualOpen: () => void;
  onOpenSettings: () => void;
  onReady?: () => void;
}) {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const workspace = useOptionalWorkspaceContext();
  const { startBackup, task: backupTask } = useSkillBackup();
  const invocationStatsQuery = useQuery(skillInvocationStatsQueryOptions());
  const invocationStats = invocationStatsQuery.data;
  const invocationStatsBySkillId = invocationStats?.by_skill_id;
  const assetViewMode = useSkillsUiStore((state) => state.catalog.viewMode);
  const kindFilters = useSkillsUiStore((state) => state.catalog.kindFilters);
  const sourceFilters = useSkillsUiStore(
    (state) => state.catalog.sourceFilters,
  );
  const sortBy = useSkillsUiStore((state) => state.catalog.sortBy);
  const sortDirection = useSkillsUiStore(
    (state) => state.catalog.sortDirection,
  );
  const updateCatalog = useSkillsUiStore((state) => state.updateCatalog);
  const setCatalogScrollTop = useSkillsUiStore(
    (state) => state.setCatalogScrollTop,
  );
  const setAssetViewMode = (viewMode: AssetViewMode) =>
    updateCatalog((slice) => ({ ...slice, viewMode }));
  const setKindFilters = (
    next: AssetKind[] | ((current: AssetKind[]) => AssetKind[]),
  ) =>
    updateCatalog((slice) => ({
      ...slice,
      kindFilters: typeof next === "function" ? next(slice.kindFilters) : next,
    }));
  const setSourceFilters = (
    next: string[] | ((current: string[]) => string[]),
  ) =>
    updateCatalog((slice) => ({
      ...slice,
      sourceFilters:
        typeof next === "function" ? next(slice.sourceFilters) : next,
    }));
  const setSortBy = (nextSort: AssetSortBy) =>
    updateCatalog((slice) => ({ ...slice, sortBy: nextSort }));
  const setSortDirection = (
    next:
      | AssetSortDirection
      | ((current: AssetSortDirection) => AssetSortDirection),
  ) =>
    updateCatalog((slice) => ({
      ...slice,
      sortDirection:
        typeof next === "function" ? next(slice.sortDirection) : next,
    }));
  const [initialScrollTop] = useState(
    () => useSkillsUiStore.getState().catalog.scrollTop,
  );
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const virtualListRef = useRef<VirtualizedCollectionHandle | null>(null);
  const reportScrollTop = useRafScrollReporter(setCatalogScrollTop);
  const [editingAsset, setEditingAsset] = useState<Asset | null>(null);
  const [deletingAsset, setDeletingAsset] = useState<Asset | null>(null);
  const [assetGroups, setAssetGroups] = useState<AssetGroupDetail[]>([]);
  const [assetActionBusy, setAssetActionBusy] = useState(false);
  const visibleAssets = useMemo(
    () =>
      filterAssets(catalog.assets, {
        invocationStatsBySkillId,
        kindFilters,
        query: catalog.query,
        sortBy,
        sortDirection,
        sourceFilters,
      }),
    [
      catalog.assets,
      catalog.query,
      invocationStatsBySkillId,
      kindFilters,
      sortBy,
      sortDirection,
      sourceFilters,
    ],
  );
  const kindFilterOptions = useMemo(
    () =>
      buildKindFilterOptions(catalog.assets).map(({ count, kind }) => ({
        label: `${assetKindLabel(kind, t)} (${count})`,
        value: kind,
      })),
    [catalog.assets, t],
  );
  const sourceFilterOptions = useMemo(() => {
    const countBySourceId = new Map<string, number>();
    catalog.assets.forEach((asset) => {
      countBySourceId.set(
        asset.source_id,
        (countBySourceId.get(asset.source_id) ?? 0) + 1,
      );
    });

    return catalog.sources
      .filter((source) => countBySourceId.has(source.id))
      .map((source) => ({
        label: `${source.name} (${countBySourceId.get(source.id) ?? 0})`,
        value: source.id,
      }));
  }, [catalog.assets, catalog.sources]);
  const currentEditingAsset = editingAsset
    ? (catalog.assets.find((asset) => asset.id === editingAsset.id) ??
      editingAsset)
    : null;

  useEffect(() => {
    if (!catalog.focusRequest) {
      return;
    }
    const targetId = catalog.focusRequest.id;
    setKindFilters([]);
    setSourceFilters([]);
    setAssetViewMode("list");
    const frame = window.requestAnimationFrame(() => {
      if (
        virtualListRef.current?.scrollToKey(targetId, {
          align: "center",
          behavior: "smooth",
        })
      ) {
        return;
      }
      const escaped =
        typeof CSS !== "undefined" && typeof CSS.escape === "function"
          ? CSS.escape(targetId)
          : targetId.replace(/"/g, '\\"');
      const row = document.querySelector<HTMLElement>(
        `[data-asset-id="${escaped}"]`,
      );
      row?.scrollIntoView?.({ block: "center", behavior: "smooth" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [catalog.focusRequest]);

  useEffect(() => {
    if (!catalog.loading) {
      onReady?.();
    }
  }, [catalog.loading]);

  useEffect(() => {
    if (!editingAsset) {
      return;
    }

    void refreshAssetGroups();
  }, [editingAsset]);

  useEffect(() => {
    if (
      editingAsset &&
      !catalog.assets.some((asset) => asset.id === editingAsset.id)
    ) {
      setEditingAsset(null);
    }
  }, [catalog.assets, editingAsset]);

  async function refreshAssetGroups() {
    try {
      setAssetGroups(await listSkillGroups());
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleSaveAssetDescription(description: string | null) {
    if (!editingAsset) {
      return;
    }

    setAssetActionBusy(true);
    try {
      const savedAsset = await updateAssetDescription(
        editingAsset.id,
        description,
      );
      catalog.applyAssetUpdate({ ...editingAsset, ...savedAsset });
      notify.success({
        messageKey: "asset.notification.updated",
        messageParams: { name: savedAsset.name },
      });
      setEditingAsset(null);
    } catch (error) {
      notify.error(errorMessage(error));
    } finally {
      setAssetActionBusy(false);
    }
  }

  async function handleDeleteAsset(unmount: boolean) {
    if (!deletingAsset) {
      return;
    }

    setAssetActionBusy(true);
    try {
      const deletedAsset = await deleteAsset(deletingAsset.id, unmount);
      catalog.removeAsset(deletedAsset.id);
      notify.success({
        messageKey: "asset.notification.deleted",
        messageParams: { name: deletedAsset.name },
      });
      setDeletingAsset(null);
    } catch (error) {
      notify.error(errorMessage(error));
    } finally {
      setAssetActionBusy(false);
    }
  }

  async function handleBackupAsset() {
    if (!editingAsset) {
      return;
    }

    try {
      await startBackup([editingAsset.id]);
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleSetAssetGroupMembership(
    group: AssetGroupDetail,
    enabled: boolean,
  ) {
    if (!editingAsset) {
      return;
    }

    const manualAssetIds = new Set(group.manual_asset_ids);
    if (enabled) {
      manualAssetIds.add(editingAsset.id);
    } else {
      manualAssetIds.delete(editingAsset.id);
    }

    setAssetActionBusy(true);
    try {
      const savedGroup = await setSkillGroupManualMembers(group.group.id, [
        ...manualAssetIds,
      ]);
      setAssetGroups((current) =>
        current.map((candidate) =>
          candidate.group.id === savedGroup.group.id ? savedGroup : candidate,
        ),
      );
      if (enabled) {
        await queryClient.invalidateQueries({
          queryKey: catalogKeys.mountStatuses(),
        });
      }
      notify.success({
        messageKey: "asset.notification.groupUpdated",
        messageParams: { name: editingAsset.name },
      });
    } catch (error) {
      notify.error(errorMessage(error));
    } finally {
      setAssetActionBusy(false);
    }
  }

  async function handleToggleAssetMount(profileId: string) {
    if (!editingAsset) {
      return;
    }

    setAssetActionBusy(true);
    try {
      await catalog.toggleMountProfile(editingAsset.id, profileId);
    } finally {
      setAssetActionBusy(false);
    }
  }

  return (
    <WorkspacePageShell
      header={
        <PageHeader
          actions={
            <PageMetrics
              metrics={[
                {
                  label: t("metric.skillInvocations"),
                  value:
                    invocationStatsQuery.isLoading ||
                    invocationStatsQuery.isError
                      ? "—"
                      : (invocationStats?.total_turn_invocations ?? 0),
                },
                {
                  label: t("metric.sources"),
                  value:
                    catalog.sources.length > 0
                      ? catalog.sources.length
                      : (catalog.overview?.source_count ?? 0),
                },
                {
                  label: t("metric.supportedApps"),
                  value:
                    catalog.profiles.length > 0
                      ? catalog.profiles.length
                      : (catalog.overview?.profile_count ?? 0),
                },
              ]}
            />
          }
          eyebrow={t("catalog.page.subtitle")}
          icon={<Sparkles size={21} />}
          title={t("catalog.page.title")}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      }
      toolbar={
        <AssetToolbar
          actionGroups={[
            [
              {
                disabled: catalog.busy || catalog.refreshingMountStatus,
                icon: <RefreshCw size={17} />,
                label: t("toolbar.refreshMountStatus"),
                onClick: () => void catalog.refreshMountStatus(),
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
          ]}
          ariaLabel={t("toolbar.aria.assetActions")}
          filterItems={[
            {
              id: "kind",
              activeCount: kindFilters.length,
              overflowPriority: 10,
              render: () => (
                <ToolbarMultiSelectDropdown
                  allLabel={t("toolbar.filter.all", {
                    count: catalog.assets.length,
                  })}
                  ariaLabel={t("toolbar.filter.kind")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<Filter size={15} />}
                  label={t("toolbar.filter.kind")}
                  onClear={() => setKindFilters([])}
                  onToggleValue={(value) =>
                    setKindFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={kindFilterOptions}
                  selectedValues={kindFilters}
                />
              ),
            },
            {
              id: "source",
              activeCount: sourceFilters.length,
              overflowPriority: 20,
              render: () => (
                <ToolbarMultiSelectDropdown
                  allLabel={t("toolbar.filter.sourceAll", {
                    count: catalog.sources.length,
                  })}
                  ariaLabel={t("toolbar.filter.source")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<FolderOpen size={15} />}
                  label={t("toolbar.filter.source")}
                  onClear={() => setSourceFilters([])}
                  onToggleValue={(value) =>
                    setSourceFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={sourceFilterOptions}
                  selectedValues={sourceFilters}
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
                  onChange={(nextSort) => {
                    setSortBy(nextSort);
                    if (
                      nextSort === "invocations" &&
                      sortBy !== "invocations"
                    ) {
                      setSortDirection("desc");
                    }
                  }}
                  options={[
                    {
                      label: t("toolbar.sort.invocations"),
                      value: "invocations",
                    },
                    { label: t("toolbar.sort.createdAt"), value: "created" },
                    { label: t("toolbar.sort.updatedAt"), value: "updated" },
                    { label: t("toolbar.sort.name"), value: "name" },
                    { label: t("toolbar.sort.kind"), value: "kind" },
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
          onQueryChange={catalog.setQuery}
          onViewModeChange={setAssetViewMode}
          query={catalog.query}
          searchPlaceholder={t("toolbar.searchPlaceholder")}
          searchSubmitLabel={t("toolbar.searchSubmit")}
          sticky
          stickyBleed
          viewAriaLabel={t("toolbar.view.aria")}
          viewMode={assetViewMode}
          viewOptions={[
            {
              icon: <LayoutList size={17} />,
              label: t("toolbar.view.list"),
              value: "list",
            },
            {
              icon: <Grid3X3 size={17} />,
              label: t("toolbar.view.grid"),
              value: "grid",
            },
          ]}
        />
      }
    >
      <PrimaryScrollRestorer
        ready={!catalog.loading && visibleAssets.length > 0}
        resetKey={`catalog-${assetViewMode}`}
        scrollElementRef={scrollRef}
        targetScrollTop={initialScrollTop}
        virtualized={
          assetViewMode === "list" &&
          renderingFlags.conversationListVirtualization &&
          visibleAssets.length >= VIRTUALIZATION_MIN_ITEMS
        }
      />
      <RenderSafeScrollSurface
        className="min-h-0 flex-1"
        onScroll={(event) => reportScrollTop(event.currentTarget.scrollTop)}
        ref={scrollRef}
        scrollRole="primary"
        tabIndex={0}
        aria-label={t("asset.list.aria")}
      >
        {catalog.loading ? (
          <AppSkeleton
            label={t("common.loading")}
            layout="list"
            layoutProps={{ rows: 8 }}
            scope="content"
          />
        ) : (
          <AssetList
            appShortcuts={catalog.appShortcuts}
            assetMountStatuses={catalog.assetMountStatuses}
            assets={visibleAssets}
            expandedIds={catalog.expandedIds}
            invocationStatsBySkillId={invocationStatsBySkillId}
            invocationStatsError={invocationStatsQuery.isError}
            invocationStatsLoading={invocationStatsQuery.isLoading}
            onDeleteAsset={setDeletingAsset}
            onEditAsset={setEditingAsset}
            onOpenSkillInvocations={workspace?.openSkillInvocations}
            onRevealPath={(path) => void catalog.revealPath(path)}
            onToggleAsset={catalog.toggleAsset}
            onToggleMount={catalog.toggleMountProfile}
            profiles={catalog.profiles}
            scrollElementRef={scrollRef}
            showInvocationMetric
            sources={catalog.sources}
            viewMode={assetViewMode}
            virtualListRef={virtualListRef}
          />
        )}
      </RenderSafeScrollSurface>
      <AssetEditDialog
        asset={currentEditingAsset}
        backupTask={backupTask}
        busy={assetActionBusy}
        groups={assetGroups}
        mountStatuses={catalog.assetMountStatuses}
        onBackup={handleBackupAsset}
        onClose={() => setEditingAsset(null)}
        onSetGroupMembership={handleSetAssetGroupMembership}
        onSubmit={handleSaveAssetDescription}
        onToggleMount={handleToggleAssetMount}
        profiles={catalog.profiles}
        source={catalog.sources.find(
          (source) => source.id === editingAsset?.source_id,
        )}
      />
      <AssetDeleteDialog
        asset={deletingAsset}
        busy={assetActionBusy}
        mountStatuses={catalog.assetMountStatuses}
        onClose={() => setDeletingAsset(null)}
        onConfirm={handleDeleteAsset}
      />
    </WorkspacePageShell>
  );
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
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

function buildKindFilterOptions(assets: Asset[]) {
  const countByKind = new Map<AssetKind, number>();
  assets.forEach((asset) => {
    countByKind.set(asset.kind, (countByKind.get(asset.kind) ?? 0) + 1);
  });

  return [...countByKind.entries()]
    .map(([kind, count]) => ({ count, kind }))
    .sort((first, second) => first.kind.localeCompare(second.kind));
}
