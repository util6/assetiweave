import { useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { catalogKeys } from "../../app/query/catalogQueries";
import { useSkillBackup } from "../../app/backgroundTasks/SkillBackupProvider";
import { useCatalogTasks } from "../../app/backgroundTasks/CatalogTaskProvider";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { notify } from "../../store/notifications/notificationStore";
import { useSkillsUiStore } from "../../store/ui/skillsUiStore";
import {
  ArrowDownWideNarrow,
  Columns3,
  DatabaseZap,
  DownloadCloud,
  Filter,
  FolderPlus,
  GitBranch,
  LayoutList,
  Power,
  RefreshCw,
  Settings,
} from "lucide-react";
import { AssetDeleteDialog } from "../../components/assets/AssetDeleteDialog";
import { AssetEditDialog } from "../../components/assets/AssetEditDialog";
import {
  AssetToolbar,
  type AssetToolbarViewMode,
} from "../../components/assets/AssetToolbar";
import { ConfirmDialog } from "../../components/common/ConfirmDialog";
import {
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
} from "../../components/common/DataToolbar";
import {
  PrimaryScrollRestorer,
  RenderSafeScrollSurface,
} from "../../components/common/rendering";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AppSkeleton } from "../../components/foundation/skeleton";
import { SourceEditDialog } from "../../components/sources/SourceEditDialog";
import { SkillAcquireDialog } from "../../components/sources/SkillAcquireDialog";
import { SourceGitUpdateDialog } from "../../components/sources/SourceGitUpdateDialog";
import { SourceList } from "../../components/sources/SourceList";
import { SourceImportDialog } from "../../components/sources/SourceImportDialog";
import { SourceSummary } from "../../components/sources/SourceSummary";
import { useSourcesController } from "../../hooks/sources/useSourcesController";
import { sourceKindLabel } from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import {
  deleteAsset,
  listSkillGroups,
  rehydrateSkills,
  selectSourceDirectory,
  setSkillGroupManualMembers,
  updateAssetDescription,
} from "../../services/catalog";
import type {
  AppShortcut,
  Asset,
  AssetGroupDetail,
  AssetMountStatus,
  Source,
  SourceKind,
  TargetProfile,
} from "../../types";
import { getBackupableSkillAssets } from "../../utils/skillBackup";
import { isManagedSkillSource } from "../../utils/sourcePolicy";

type SourceViewMode = Extract<AssetToolbarViewMode, "list" | "columns">;
type SourceStatusFilter = "enabled" | "disabled" | "issue";
type SourceSortBy = "priority" | "name" | "asset-count" | "last-scanned";

export function SourcesPage({
  appShortcuts,
  assetMountStatuses,
  assets,
  expandedAssetIds,
  onAssetReveal,
  onApplyAssetUpdate,
  onCatalogRefresh,
  onManualOpen,
  onOpenSettings,
  onRefreshMountStatus,
  onRemoveAsset,
  onReady,
  onSetSourceMountProfile,
  onToggleAsset,
  onToggleMount,
  profiles,
  refreshingMountStatus,
}: {
  appShortcuts: AppShortcut[];
  assetMountStatuses: AssetMountStatus[];
  assets: Asset[];
  expandedAssetIds: Set<string>;
  onAssetReveal: (path: string) => void;
  onApplyAssetUpdate: (asset: Asset) => void;
  onCatalogRefresh: (assets?: Asset[]) => Promise<void>;
  onManualOpen: () => void;
  onOpenSettings: () => void;
  onRefreshMountStatus: () => Promise<void>;
  onRemoveAsset: (assetId: string) => void;
  onReady?: () => void;
  onSetSourceMountProfile: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleAsset: (assetId: string) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  refreshingMountStatus: boolean;
}) {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const { startBackup, task: backupTask } = useSkillBackup();
  const { sourceScan, startSourceScan } = useCatalogTasks();
  const sources = useSourcesController(
    onCatalogRefresh,
    startSourceScan,
    sourceScan,
  );
  const [importDialogOpen, setImportDialogOpen] = useState(false);
  const [acquireDialogOpen, setAcquireDialogOpen] = useState(false);
  const [gitUpdateDialogOpen, setGitUpdateDialogOpen] = useState(false);
  const [editingSource, setEditingSource] = useState<Source | null>(null);
  const [deletingSource, setDeletingSource] = useState<Source | null>(null);
  const [splittingSource, setSplittingSource] = useState<Source | null>(null);
  const [editingAsset, setEditingAsset] = useState<Asset | null>(null);
  const [deletingAsset, setDeletingAsset] = useState<Asset | null>(null);
  const [assetGroups, setAssetGroups] = useState<AssetGroupDetail[]>([]);
  const [assetActionBusy, setAssetActionBusy] = useState(false);
  const viewMode = useSkillsUiStore((state) => state.sources.viewMode);
  const kindFilters = useSkillsUiStore((state) => state.sources.kindFilters);
  const statusFilters = useSkillsUiStore(
    (state) => state.sources.statusFilters,
  );
  const sortBy = useSkillsUiStore((state) => state.sources.sortBy);
  const sortDirection = useSkillsUiStore(
    (state) => state.sources.sortDirection,
  );
  const updateSources = useSkillsUiStore((state) => state.updateSources);
  const setSourcesScrollTop = useSkillsUiStore(
    (state) => state.setSourcesScrollTop,
  );
  const setViewMode = (nextMode: SourceViewMode) =>
    updateSources((slice) => ({ ...slice, viewMode: nextMode }));
  const setKindFilters = (
    next: SourceKind[] | ((current: SourceKind[]) => SourceKind[]),
  ) =>
    updateSources((slice) => ({
      ...slice,
      kindFilters: typeof next === "function" ? next(slice.kindFilters) : next,
    }));
  const setStatusFilters = (
    next:
      | SourceStatusFilter[]
      | ((current: SourceStatusFilter[]) => SourceStatusFilter[]),
  ) =>
    updateSources((slice) => ({
      ...slice,
      statusFilters:
        typeof next === "function" ? next(slice.statusFilters) : next,
    }));
  const setSortBy = (nextSort: SourceSortBy) =>
    updateSources((slice) => ({ ...slice, sortBy: nextSort }));
  const setSortDirection = (
    next: ("asc" | "desc") | ((current: "asc" | "desc") => "asc" | "desc"),
  ) =>
    updateSources((slice) => ({
      ...slice,
      sortDirection:
        typeof next === "function" ? next(slice.sortDirection) : next,
    }));
  const [initialScrollTop] = useState(
    () => useSkillsUiStore.getState().sources.scrollTop,
  );
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const reportScrollTop = useRafScrollReporter(setSourcesScrollTop);
  const currentEditingAsset = editingAsset
    ? (sources.sourceAssets.find((asset) => asset.id === editingAsset.id) ??
      assets.find((asset) => asset.id === editingAsset.id) ??
      editingAsset)
    : null;

  useEffect(() => {
    if (!sources.loading) {
      onReady?.();
    }
  }, [sources.loading]);
  const visibleSources = useMemo(
    () =>
      filterAndSortSources({
        assetCounts: sources.assetCounts,
        kindFilters,
        sortBy,
        sortDirection,
        sources: sources.filteredSources,
        statusFilters,
      }),
    [
      kindFilters,
      sortBy,
      sortDirection,
      sources.assetCounts,
      sources.filteredSources,
      statusFilters,
    ],
  );
  const sourceKindOptions = useMemo(() => {
    const countByKind = new Map<SourceKind, number>();
    sources.sources.forEach((source) =>
      countByKind.set(source.kind, (countByKind.get(source.kind) ?? 0) + 1),
    );
    return [...countByKind.entries()]
      .sort(([left], [right]) => left.localeCompare(right))
      .map(([kind, count]) => ({
        label: `${sourceKindLabel(kind, t)} (${count})`,
        value: kind,
      }));
  }, [sources.sources, t]);
  const sourceStatusOptions = useMemo(
    () => [
      {
        label: t("toolbar.filter.enabled", {
          count: sources.sources.filter((source) => source.enabled).length,
        }),
        value: "enabled" as const,
      },
      {
        label: t("toolbar.filter.disabled", {
          count: sources.sources.filter((source) => !source.enabled).length,
        }),
        value: "disabled" as const,
      },
      {
        label: t("toolbar.filter.issue", {
          count: sources.sources.filter((source) => hasSourceIssue(source))
            .length,
        }),
        value: "issue" as const,
      },
    ],
    [sources.sources, t],
  );
  const sourceBackupAssets = useMemo(() => {
    if (!editingSource) {
      return [];
    }
    return getBackupableSkillAssets(
      sources.sourceAssets.filter(
        (asset) => asset.source_id === editingSource.id,
      ),
    );
  }, [editingSource, sources.sourceAssets]);

  useEffect(() => {
    if (!editingAsset) {
      return;
    }

    void refreshAssetGroups();
  }, [editingAsset]);

  useEffect(() => {
    if (
      editingAsset &&
      !sources.sourceAssets.some((asset) => asset.id === editingAsset.id)
    ) {
      setEditingAsset(null);
    }
  }, [editingAsset, sources.sourceAssets]);

  async function refreshAssetGroups() {
    try {
      setAssetGroups(await listSkillGroups());
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleDeleteSource() {
    if (!deletingSource) {
      return;
    }
    if (isProtectedSource(deletingSource)) {
      notify.error(t("source.delete.protected"));
      setDeletingSource(null);
      return;
    }

    try {
      await sources.removeSource(deletingSource);
      setDeletingSource(null);
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleSplitSource() {
    if (!splittingSource) {
      return;
    }

    try {
      await sources.splitSource(splittingSource.id);
      setSplittingSource(null);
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
      const nextAsset = { ...editingAsset, ...savedAsset };
      onApplyAssetUpdate(nextAsset);
      sources.applySourceAssetUpdate(nextAsset);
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
      onRemoveAsset(deletedAsset.id);
      sources.removeSourceAsset(deletedAsset.id);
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

  async function handleBackupSourceAssets() {
    if (sourceBackupAssets.length === 0) {
      return;
    }

    try {
      await startBackup(sourceBackupAssets.map((asset) => asset.id));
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
      await onToggleMount(editingAsset.id, profileId);
    } finally {
      setAssetActionBusy(false);
    }
  }

  async function handleSaveSource(source: Source) {
    try {
      await sources.saveSource(source);
      setEditingSource(null);
    } catch (error) {
      notify.error(errorMessage(error));
    }
  }

  async function handleRehydrateSource(source: Source) {
    setAssetActionBusy(true);
    try {
      const result = await rehydrateSkills({
        sourceId: source.id,
        mode: "branch",
        dryRun: false,
        reconcile: true,
      });
      await queryClient.invalidateQueries({ queryKey: catalogKeys.root() });
      await onCatalogRefresh();
      await onRefreshMountStatus();
      notify.success(
        t("source.rehydrate.success", {
          skills: result.rescannedSkillCount,
          sources: result.sources.length,
        }),
      );
    } catch (error) {
      notify.error(
        t("source.rehydrate.failed", { message: errorMessage(error) }),
      );
    } finally {
      setAssetActionBusy(false);
    }
  }

  const sourceListNode = (
    <SourceList
      appShortcuts={appShortcuts}
      assetMountStatuses={assetMountStatuses}
      assets={sources.sourceAssets}
      busy={sources.busy || assetActionBusy}
      expandedAssetIds={expandedAssetIds}
      onDelete={setDeletingSource}
      onDeleteAsset={setDeletingAsset}
      onEdit={setEditingSource}
      onEditAsset={setEditingAsset}
      onAssetReveal={onAssetReveal}
      onRehydrate={(source) => void handleRehydrateSource(source)}
      onReveal={(path) => void sources.revealPath(path)}
      onSetSourceMountProfile={(assetIds, profileId, enabled) =>
        void onSetSourceMountProfile(assetIds, profileId, enabled)
      }
      onSplit={setSplittingSource}
      onToggleAsset={onToggleAsset}
      onToggleMount={onToggleMount}
      profiles={profiles}
      sources={visibleSources}
      viewMode={viewMode}
    />
  );

  return (
    <WorkspacePageShell
      header={
        <PageHeader
          actions={
            <SourceSummary
              assets={sources.summary.assets}
              enabled={sources.summary.enabled}
              issues={sources.summary.issues}
              total={sources.summary.total}
            />
          }
          eyebrow={t("source.page.subtitle")}
          icon={<DatabaseZap size={21} />}
          title={t("source.page.title")}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      }
      toolbar={
        <AssetToolbar
          actionGroups={[
            [
              {
                disabled: sources.busy || refreshingMountStatus,
                icon: <RefreshCw size={17} />,
                label: t("toolbar.refreshMountStatus"),
                onClick: () => void onRefreshMountStatus(),
                role: "direct",
              },
            ],
            [
              {
                disabled: sources.busy,
                icon: <DownloadCloud size={17} />,
                label: t("source.toolbar.discover"),
                onClick: () => setAcquireDialogOpen(true),
                role: "dialog",
                text: t("source.toolbar.discover"),
              },
              {
                disabled: sources.busy,
                icon: <GitBranch size={17} />,
                label: t("source.toolbar.gitPull"),
                onClick: () => setGitUpdateDialogOpen(true),
                role: "dialog",
                text: t("source.toolbar.gitPull"),
              },
              {
                icon: <Settings size={17} />,
                label: t("toolbar.settings"),
                onClick: onOpenSettings,
                role: "dialog",
              },
            ],
            [
              {
                disabled: sources.busy,
                icon: <FolderPlus size={17} />,
                label: t("source.toolbar.add"),
                onClick: () => setImportDialogOpen(true),
                primary: true,
                role: "primary",
                text: t("source.toolbar.add"),
              },
            ],
          ]}
          ariaLabel={t("source.page.title")}
          filterItems={[
            {
              id: "kind",
              activeCount: kindFilters.length,
              overflowPriority: 10,
              render: () => (
                <ToolbarMultiSelectDropdown
                  allLabel={t("toolbar.filter.kindAll", {
                    count: sources.sources.length,
                  })}
                  ariaLabel={t("source.toolbar.kindFilter")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<Filter size={15} />}
                  label={t("source.toolbar.kindFilter")}
                  onClear={() => setKindFilters([])}
                  onToggleValue={(value) =>
                    setKindFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={sourceKindOptions}
                  selectedValues={kindFilters}
                />
              ),
            },
            {
              id: "status",
              activeCount: statusFilters.length,
              overflowPriority: 20,
              render: () => (
                <ToolbarMultiSelectDropdown
                  allLabel={t("toolbar.filter.statusAll", {
                    count: sources.sources.length,
                  })}
                  ariaLabel={t("source.toolbar.statusFilter")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<Power size={15} />}
                  label={t("source.toolbar.statusFilter")}
                  onClear={() => setStatusFilters([])}
                  onToggleValue={(value) =>
                    setStatusFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={sourceStatusOptions}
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
                      label: t("source.toolbar.sort.priority"),
                      value: "priority",
                    },
                    { label: t("toolbar.sort.name"), value: "name" },
                    {
                      label: t("source.toolbar.sort.assetCount"),
                      value: "asset-count",
                    },
                    {
                      label: t("source.toolbar.sort.lastScanned"),
                      value: "last-scanned",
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
          onQueryChange={sources.setQuery}
          onViewModeChange={setViewMode}
          query={sources.query}
          searchPlaceholder={t("source.toolbar.searchPlaceholder")}
          searchSubmitLabel={t("source.toolbar.searchSubmit")}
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
      }
    >
      {!sources.loading &&
      viewMode === "columns" &&
      visibleSources.length > 0 ? (
        sourceListNode
      ) : (
        <>
          <PrimaryScrollRestorer
            ready={!sources.loading && visibleSources.length > 0}
            resetKey={`sources-${viewMode}`}
            scrollElementRef={scrollRef}
            targetScrollTop={initialScrollTop}
          />
          <RenderSafeScrollSurface
            aria-label={t("source.page.title")}
            className="min-h-0 flex-1"
            onScroll={(event) => reportScrollTop(event.currentTarget.scrollTop)}
            ref={scrollRef}
            scrollRole="primary"
            tabIndex={0}
          >
            {sources.loading ? (
              <AppSkeleton
                label={t("common.loading")}
                layout="list"
                layoutProps={{ rows: 6 }}
                scope="content"
              />
            ) : (
              sourceListNode
            )}
          </RenderSafeScrollSurface>
        </>
      )}

      <SourceImportDialog
        busy={sources.busy}
        onClose={() => setImportDialogOpen(false)}
        onPickRootPath={() =>
          selectSourceDirectory(t("source.import.dialogTitle"))
        }
        onSubmit={sources.importSource}
        open={importDialogOpen}
        suggestedPriority={sources.nextPriority}
      />
      <SkillAcquireDialog
        onAcquired={sources.scanAllSources}
        onClose={() => setAcquireDialogOpen(false)}
        open={acquireDialogOpen}
      />
      <SourceGitUpdateDialog
        onClose={() => setGitUpdateDialogOpen(false)}
        onSuccess={sources.scanAllSources}
        open={gitUpdateDialogOpen}
        sources={sources.sources}
      />
      <SourceEditDialog
        backupAssetIds={sourceBackupAssets.map((asset) => asset.id)}
        backupAssetCount={sourceBackupAssets.length}
        backupTask={backupTask}
        busy={sources.busy || assetActionBusy}
        onClose={() => setEditingSource(null)}
        onBackup={handleBackupSourceAssets}
        onPickRootPath={() =>
          selectSourceDirectory(t("source.import.dialogTitle"))
        }
        onSubmit={handleSaveSource}
        source={editingSource}
      />
      <ConfirmDialog
        busy={sources.busy}
        confirmLabel={t("common.delete")}
        message={
          deletingSource
            ? t("source.deleteDialog.message", { name: deletingSource.name })
            : ""
        }
        onClose={() => setDeletingSource(null)}
        onConfirm={() => void handleDeleteSource()}
        open={Boolean(deletingSource)}
        title={t("source.deleteDialog.title")}
        tone="danger"
      >
        <div className="rounded-xl border border-theme-card-border bg-theme-card/65 p-3 text-body-sm text-on-surface-variant">
          {t("source.deleteDialog.detail")}
        </div>
      </ConfirmDialog>
      <ConfirmDialog
        busy={sources.busy}
        confirmLabel={t("source.action.split")}
        message={
          splittingSource
            ? `${splittingSource.name} (${splittingSource.root_path})`
            : ""
        }
        onClose={() => setSplittingSource(null)}
        onConfirm={() => void handleSplitSource()}
        open={Boolean(splittingSource)}
        title={t("source.action.splitConfirmTitle")}
        tone="default"
      >
        <div className="rounded-xl border border-theme-card-border bg-theme-card/65 p-3 text-body-sm text-on-surface-variant">
          {t("source.action.splitConfirmDesc")}
        </div>
      </ConfirmDialog>
      <AssetEditDialog
        asset={currentEditingAsset}
        backupTask={backupTask}
        busy={assetActionBusy}
        groups={assetGroups}
        mountStatuses={assetMountStatuses}
        onBackup={handleBackupAsset}
        onClose={() => setEditingAsset(null)}
        onSetGroupMembership={handleSetAssetGroupMembership}
        onSubmit={handleSaveAssetDescription}
        onToggleMount={handleToggleAssetMount}
        profiles={profiles}
        source={sources.sources.find(
          (source) => source.id === editingAsset?.source_id,
        )}
      />
      <AssetDeleteDialog
        asset={deletingAsset}
        busy={assetActionBusy}
        mountStatuses={assetMountStatuses}
        onClose={() => setDeletingAsset(null)}
        onConfirm={handleDeleteAsset}
      />
    </WorkspacePageShell>
  );
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function isProtectedSource(source: Source) {
  return isManagedSkillSource(source);
}

function filterAndSortSources({
  assetCounts,
  kindFilters,
  sortBy,
  sortDirection,
  sources,
  statusFilters,
}: {
  assetCounts: Record<string, number>;
  kindFilters: SourceKind[];
  sortBy: SourceSortBy;
  sortDirection: "asc" | "desc";
  sources: Source[];
  statusFilters: SourceStatusFilter[];
}) {
  const kindSet = new Set(kindFilters);
  const statusSet = new Set(statusFilters);

  return sources
    .filter((source) => {
      if (kindSet.size > 0 && !kindSet.has(source.kind)) {
        return false;
      }
      if (statusSet.size === 0) {
        return true;
      }
      return (
        (statusSet.has("enabled") && source.enabled) ||
        (statusSet.has("disabled") && !source.enabled) ||
        (statusSet.has("issue") && hasSourceIssue(source))
      );
    })
    .sort((left, right) =>
      compareSources(left, right, sortBy, sortDirection, assetCounts),
    );
}

function compareSources(
  left: Source,
  right: Source,
  sortBy: SourceSortBy,
  sortDirection: "asc" | "desc",
  assetCounts: Record<string, number>,
) {
  const direction = sortDirection === "asc" ? 1 : -1;
  let primary = 0;

  if (sortBy === "priority") {
    primary = left.priority - right.priority;
  } else if (sortBy === "asset-count") {
    primary = (assetCounts[left.id] ?? 0) - (assetCounts[right.id] ?? 0);
  } else if (sortBy === "last-scanned") {
    primary = compareOptionalDate(left.last_scanned_at, right.last_scanned_at);
  } else {
    primary = left.name.localeCompare(right.name);
  }

  if (primary !== 0) {
    return primary * direction;
  }

  return left.name.localeCompare(right.name) || left.id.localeCompare(right.id);
}

function hasSourceIssue(source: Source) {
  return source.last_scan_status?.startsWith("error:") ?? false;
}

function compareOptionalDate(
  left: string | null | undefined,
  right: string | null | undefined,
) {
  const leftTime = left ? Date.parse(left) : Number.NaN;
  const rightTime = right ? Date.parse(right) : Number.NaN;
  if (!Number.isFinite(leftTime) && !Number.isFinite(rightTime)) return 0;
  if (!Number.isFinite(leftTime)) return -1;
  if (!Number.isFinite(rightTime)) return 1;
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
