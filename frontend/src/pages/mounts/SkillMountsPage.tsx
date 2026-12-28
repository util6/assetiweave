import clsx from "clsx";
import {
  ArrowDownWideNarrow,
  Archive,
  AppWindow,
  Boxes,
  ChevronDown,
  ChevronRight,
  Columns3,
  FolderOpen,
  LayoutList,
  Pencil,
  Power,
  Plus,
  RefreshCw,
  Settings,
  Trash2,
} from "lucide-react";
import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  catalogKeys,
  groupsQueryOptions,
} from "../../app/query/catalogQueries";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { useSkillsUiStore } from "../../store/ui/skillsUiStore";
import { useSkillBackup } from "../../app/backgroundTasks/SkillBackupProvider";
import { notify } from "../../store/notifications/notificationStore";
import {
  AssetToolbar,
  type AssetToolbarViewMode,
} from "../../components/assets/AssetToolbar";
import { Badge } from "../../components/foundation/Badge";
import { MountStatePill } from "../../components/assets/MountStatePill";
import {
  AppShortcutIconForShortcut,
  APP_SHORTCUT_ICON_FRAME_CLASS,
} from "../../components/apps/AppShortcutIcon";
import { SkillBackupLibraryDialog } from "../../components/backup/SkillBackupLibraryDialog";
import { ConfirmDialog } from "../../components/common/ConfirmDialog";
import {
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
} from "../../components/common/DataToolbar";
import { PageMetrics } from "../../components/common/PageMetrics";
import { PathPickerInput } from "../../components/common/PathPickerInput";
import {
  PrimaryScrollRestorer,
  RenderSafeScrollSurface,
} from "../../components/common/rendering";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { DialogFrame } from "../../components/foundation/DialogFrame";
import { EmptyState as FoundationEmptyState } from "../../components/foundation/EmptyState";
import { PageHeader } from "../../components/foundation/PageHeader";
import { AppSkeleton } from "../../components/foundation/skeleton";
import { Panel as FoundationPanel } from "../../components/foundation/Panel";
import { TruncatedText } from "../../components/foundation/TruncatedText";
import {
  AppMountColumnView,
  AppMountWorkbench,
  getProfileMountCounts,
  shortcutForProfile,
  type MountScope,
} from "../../components/mounts/AppMountColumnView";
import {
  TargetLifecycleActions,
  TargetProjectionPathLine,
  TargetStrategyBadges,
} from "../../components/mounts/TargetStrategyBadges";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { SimpleSelect } from "../../components/ui/select";
import { Switch } from "../../components/ui/switch";
import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { DEFAULT_ENTITY_ACCENT_HEX } from "../../theme/themes";
import {
  createProfile,
  deleteProfile,
  migrateTargetToManifest,
  reconcileTarget,
  selectTargetDirectory,
  type SkillBackupTaskSnapshot,
  updateProfile,
} from "../../services/catalog";
import type {
  AppKind,
  AppShortcut,
  Asset,
  AssetGroupDetail,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { isDefaultAppProfileId } from "../../utils/defaultApps";
import { formatErrorMessage } from "../../utils/error";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { groupMountStatusesByAssetId } from "../../utils/mountState";
import { abbreviateHomePath } from "../../utils/path";
import {
  buildTargetProfileInput,
  defaultAppShortcut,
  displayProfilePath,
  hasProfileIdConflict,
  isProfileTargetPathUnchanged,
  targetProfileFromInput,
} from "../../utils/profile";
import { groupMemberAssetIds } from "../../utils/skillGroups";
import {
  appProfileKindOptions,
  formatAppKindLabel,
} from "./skillMountProfiles";

type SkillMountViewMode = Extract<AssetToolbarViewMode, "list" | "columns">;
type ProfileStatusFilter = "enabled" | "disabled";
type ProfileSortBy = "name" | "app-kind" | "mounted-count";

interface SkillMountsPageProps {
  appShortcuts: AppShortcut[];
  assetMountStatuses: AssetMountStatus[];
  assets: Asset[];
  onCatalogRefresh: () => Promise<void>;
  onManualOpen: () => void;
  onOpenSettings: () => void;
  onReady?: () => void;
  onRefreshMountStatus: () => Promise<void>;
  onRefreshProfiles: () => Promise<void>;
  onRevealPath: (path: string) => void;
  onSaveAppShortcuts: (shortcuts: AppShortcut[]) => Promise<AppShortcut[]>;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleMount: (assetId: string, profileId: string) => void | Promise<void>;
  profiles: TargetProfile[];
  refreshingMountStatus: boolean;
  sources: Source[];
}

interface PendingDefaultPathChange {
  editingProfile: TargetProfile;
  values: AppProfileDialogValues;
}

export function SkillMountsPage({
  appShortcuts,
  assetMountStatuses,
  assets,
  onCatalogRefresh,
  onManualOpen,
  onOpenSettings,
  onReady,
  onRefreshMountStatus,
  onRefreshProfiles,
  onRevealPath,
  onSaveAppShortcuts,
  onSetSkillMountProfiles,
  onToggleMount,
  profiles,
  refreshingMountStatus,
  sources,
}: SkillMountsPageProps) {
  const { t } = useI18n();
  const { startBackup, task: backupTask } = useSkillBackup();
  const queryClient = useQueryClient();
  const groupsQuery = useQuery(groupsQueryOptions());
  const groups = groupsQuery.data ?? [];
  const query = useSkillsUiStore((state) => state.mounts.query);
  const viewMode = useSkillsUiStore((state) => state.mounts.viewMode);
  const appKindFilters = useSkillsUiStore(
    (state) => state.mounts.appKindFilters,
  );
  const statusFilters = useSkillsUiStore((state) => state.mounts.statusFilters);
  const sortBy = useSkillsUiStore((state) => state.mounts.sortBy);
  const sortDirection = useSkillsUiStore((state) => state.mounts.sortDirection);
  const expandedProfileIdList = useSkillsUiStore(
    (state) => state.mounts.expandedProfileIds,
  );
  const selectedProfileId = useSkillsUiStore(
    (state) => state.mounts.selectedProfileId,
  );
  const selectedScopeId = useSkillsUiStore(
    (state) => state.mounts.selectedScopeId,
  );
  const updateMounts = useSkillsUiStore((state) => state.updateMounts);
  const setMountsScrollTop = useSkillsUiStore(
    (state) => state.setMountsScrollTop,
  );
  const [initialScrollTop] = useState(
    () => useSkillsUiStore.getState().mounts.scrollTop,
  );
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const reportScrollTop = useRafScrollReporter(setMountsScrollTop);

  const expandedProfileIds = useMemo(
    () => new Set(expandedProfileIdList),
    [expandedProfileIdList],
  );
  const setQuery = (nextQuery: string) =>
    updateMounts((slice) => ({ ...slice, query: nextQuery }));
  const setViewMode = (nextMode: SkillMountViewMode) =>
    updateMounts((slice) => ({ ...slice, viewMode: nextMode }));
  const setAppKindFilters = (
    next: AppKind[] | ((current: AppKind[]) => AppKind[]),
  ) =>
    updateMounts((slice) => ({
      ...slice,
      appKindFilters:
        typeof next === "function" ? next(slice.appKindFilters) : next,
    }));
  const setStatusFilters = (
    next:
      | ProfileStatusFilter[]
      | ((current: ProfileStatusFilter[]) => ProfileStatusFilter[]),
  ) =>
    updateMounts((slice) => ({
      ...slice,
      statusFilters:
        typeof next === "function" ? next(slice.statusFilters) : next,
    }));
  const setSortBy = (nextSort: ProfileSortBy) =>
    updateMounts((slice) => ({ ...slice, sortBy: nextSort }));
  const setSortDirection = (
    next: ("asc" | "desc") | ((current: "asc" | "desc") => "asc" | "desc"),
  ) =>
    updateMounts((slice) => ({
      ...slice,
      sortDirection:
        typeof next === "function" ? next(slice.sortDirection) : next,
    }));
  const setExpandedProfileIds = (
    next: Set<string> | ((current: Set<string>) => Set<string>),
  ) =>
    updateMounts((slice) => {
      const currentSet = new Set(slice.expandedProfileIds);
      const resolved = typeof next === "function" ? next(currentSet) : next;
      if (resolved === currentSet) return slice;
      return { ...slice, expandedProfileIds: [...resolved] };
    });
  const setSelectedProfileId = (
    nextId: string | null | ((current: string | null) => string | null),
  ) =>
    updateMounts((slice) => {
      const resolved =
        typeof nextId === "function" ? nextId(slice.selectedProfileId) : nextId;
      return resolved === slice.selectedProfileId
        ? slice
        : { ...slice, selectedProfileId: resolved };
    });
  const setSelectedScopeId = (nextId: string | null) =>
    updateMounts((slice) => ({ ...slice, selectedScopeId: nextId }));
  const [dialogProfile, setDialogProfile] = useState<TargetProfile | null>(
    null,
  );
  const [dialogOpen, setDialogOpen] = useState(false);
  const [backupDialogOpen, setBackupDialogOpen] = useState(false);
  const [deletingProfile, setDeletingProfile] = useState<TargetProfile | null>(
    null,
  );
  const [pendingDefaultPathChange, setPendingDefaultPathChange] =
    useState<PendingDefaultPathChange | null>(null);
  const [busy, setBusy] = useState(false);
  const loading = groupsQuery.isLoading;

  const skillAssets = useMemo(
    () => assets.filter((asset) => asset.kind === "skill"),
    [assets],
  );
  const skillAssetById = useMemo(
    () => new Map(skillAssets.map((asset) => [asset.id, asset])),
    [skillAssets],
  );
  const sourceById = useMemo(
    () => new Map(sources.map((source) => [source.id, source])),
    [sources],
  );
  const mountStatusesByAssetId = useMemo(
    () => groupMountStatusesByAssetId(assetMountStatuses),
    [assetMountStatuses],
  );
  const scopes = useMemo(
    () => buildMountScopes({ groups, skillAssetById, sources, t }),
    [groups, skillAssetById, sources, t],
  );
  const filteredProfiles = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return filterAndSortProfiles({
      appKindFilters,
      mountStatusesByAssetId,
      profiles,
      query: normalizedQuery,
      skillAssets,
      sortBy,
      sortDirection,
      statusFilters,
    });
  }, [
    appKindFilters,
    mountStatusesByAssetId,
    profiles,
    query,
    skillAssets,
    sortBy,
    sortDirection,
    statusFilters,
  ]);
  const appKindFilterOptions = useMemo(() => {
    const countByKind = new Map<AppKind, number>();
    profiles.forEach((profile) =>
      countByKind.set(
        profile.app_kind,
        (countByKind.get(profile.app_kind) ?? 0) + 1,
      ),
    );
    return [...countByKind.entries()]
      .sort(([left], [right]) => left.localeCompare(right))
      .map(([kind, count]) => ({
        label: `${formatAppKindLabel(kind)} (${count})`,
        value: kind,
      }));
  }, [profiles]);
  const profileStatusOptions = useMemo(
    () => [
      {
        label: t("toolbar.filter.enabled", {
          count: profiles.filter((profile) => profile.enabled).length,
        }),
        value: "enabled" as const,
      },
      {
        label: t("toolbar.filter.disabled", {
          count: profiles.filter((profile) => !profile.enabled).length,
        }),
        value: "disabled" as const,
      },
    ],
    [profiles, t],
  );
  const selectedProfile = useMemo(
    () =>
      filteredProfiles.find((profile) => profile.id === selectedProfileId) ??
      filteredProfiles[0] ??
      null,
    [filteredProfiles, selectedProfileId],
  );
  const selectedScope = useMemo(
    () =>
      scopes.find((scope) => scope.id === selectedScopeId) ?? scopes[0] ?? null,
    [scopes, selectedScopeId],
  );

  useEffect(() => {
    if (!loading) {
      onReady?.();
    }
  }, [loading]);

  async function handleSaveProfile(
    values: AppProfileDialogValues,
    editingProfile: TargetProfile | null,
    options: { confirmedDefaultPathChange?: boolean } = {},
  ) {
    if (
      editingProfile &&
      isDefaultAppProfileId(editingProfile.id) &&
      !options.confirmedDefaultPathChange &&
      !isProfileTargetPathUnchanged(editingProfile, values.targetPath)
    ) {
      setPendingDefaultPathChange({ editingProfile, values });
      return;
    }

    setBusy(true);
    try {
      const input = buildTargetProfileInput(values, editingProfile);
      const existingProfile = profiles.find(
        (profile) => profile.id === input.id,
      );
      if (
        !editingProfile &&
        input.id &&
        hasProfileIdConflict(input.id, profiles)
      ) {
        input.include = existingProfile?.include ?? input.include;
        input.exclude = existingProfile?.exclude ?? input.exclude;
        input.safety = existingProfile?.safety ?? input.safety;
        input.supported_kinds =
          existingProfile?.supported_kinds ?? input.supported_kinds;
      }

      const baseProfile = existingProfile ?? editingProfile;
      const keepDisplayTargetPaths = Boolean(
        editingProfile &&
        isProfileTargetPathUnchanged(editingProfile, values.targetPath),
      );
      const savedProfile = baseProfile
        ? await updateProfile({
            ...baseProfile,
            ...targetProfileFromInput(input),
            display_target_paths: keepDisplayTargetPaths
              ? baseProfile.display_target_paths
              : undefined,
          })
        : await createProfile(input);
      const shortcut = defaultAppShortcut(savedProfile, {
        accentColor: values.accentColor,
        displayIcon:
          values.displayIcon.trim() ||
          defaultAppShortcut(savedProfile).displayIcon,
        enabled: values.shortcutEnabled,
      });
      await onSaveAppShortcuts([
        ...appShortcuts.filter(
          (candidate) => candidate.profileId !== shortcut.profileId,
        ),
        shortcut,
      ]);
      await onRefreshProfiles();
      setDialogOpen(false);
      setDialogProfile(null);
      setSelectedProfileId(savedProfile.id);
    } catch (error) {
      notify.error(formatErrorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function handleMigrateTargetToManifest(profile: TargetProfile) {
    setBusy(true);
    try {
      const result = await migrateTargetToManifest(profile.id, false);
      await queryClient.invalidateQueries({ queryKey: catalogKeys.root() });
      await onRefreshProfiles();
      await onRefreshMountStatus();
      notify.success(
        t("target.migrate.success", {
          migrated: result.migrated_skills.length,
          name: profile.name,
          removed: result.removed_symlinks.length,
        }),
      );
    } catch (error) {
      notify.error(
        t("target.migrate.failed", { message: formatErrorMessage(error) }),
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleReconcileTarget(profile: TargetProfile) {
    setBusy(true);
    try {
      const results = await reconcileTarget(profile.id, false);
      const summary = results[0];
      await queryClient.invalidateQueries({ queryKey: catalogKeys.root() });
      await onRefreshProfiles();
      await onRefreshMountStatus();
      notify.success(
        t("target.reconcile.success", {
          applied: summary?.applied_count ?? 0,
          name: profile.name,
          removed: summary?.removed_count ?? 0,
        }),
      );
    } catch (error) {
      notify.error(
        t("target.reconcile.failed", { message: formatErrorMessage(error) }),
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleDeleteProfile(profile: TargetProfile) {
    if (isDefaultAppProfileId(profile.id)) {
      notify.error(
        t("appMount.deleteDialog.defaultBlocked", { name: profile.name }),
      );
      setDeletingProfile(null);
      return;
    }

    setBusy(true);
    try {
      await deleteProfile(profile.id);
      await onSaveAppShortcuts(
        appShortcuts.filter((shortcut) => shortcut.profileId !== profile.id),
      );
      await onRefreshProfiles();
      setSelectedProfileId((current) =>
        current === profile.id ? null : current,
      );
      setDeletingProfile(null);
    } catch (error) {
      notify.error(formatErrorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function handleBackupSkill(asset: Asset) {
    try {
      await startBackup([asset.id]);
    } catch (error) {
      notify.error(formatErrorMessage(error));
    }
  }

  function toggleExpanded(profileId: string) {
    setExpandedProfileIds((current) => {
      const next = new Set(current);
      if (next.has(profileId)) {
        next.delete(profileId);
      } else {
        next.add(profileId);
      }
      return next;
    });
  }

  return (
    <WorkspacePageShell
      header={
        <PageHeader
          actions={
            <PageMetrics
              metrics={[
                { label: t("appMount.metric.apps"), value: profiles.length },
                {
                  label: t("appMount.metric.skills"),
                  value: skillAssets.length,
                },
              ]}
            />
          }
          eyebrow={t("appMount.page.subtitle")}
          icon={<Boxes size={21} />}
          title={t("appMount.page.title")}
          titleAction={<ManualHelpButton onOpen={onManualOpen} />}
        />
      }
      toolbar={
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
                disabled: busy,
                icon: <Archive size={17} />,
                label: t("backup.action.open"),
                onClick: () => setBackupDialogOpen(true),
                role: "dialog",
                text: t("backup.action.open"),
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
                disabled: busy,
                icon: <Plus size={17} />,
                label: t("appMount.action.import"),
                onClick: () => {
                  setDialogProfile(null);
                  setDialogOpen(true);
                },
                primary: true,
                role: "primary",
                text: t("appMount.action.import"),
              },
            ],
          ]}
          ariaLabel={t("appMount.page.title")}
          filterItems={[
            {
              id: "app-kind",
              activeCount: appKindFilters.length,
              overflowPriority: 10,
              render: () => (
                <ToolbarMultiSelectDropdown
                  allLabel={t("appMount.toolbar.appKindAll", {
                    count: profiles.length,
                  })}
                  ariaLabel={t("appMount.toolbar.appKindFilter")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<AppWindow size={15} />}
                  label={t("appMount.toolbar.appKindFilter")}
                  onClear={() => setAppKindFilters([])}
                  onToggleValue={(value) =>
                    setAppKindFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={appKindFilterOptions}
                  selectedValues={appKindFilters}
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
                    count: profiles.length,
                  })}
                  ariaLabel={t("appMount.toolbar.statusFilter")}
                  clearLabel={t("toolbar.filter.clear")}
                  emptyLabel={t("toolbar.filter.empty")}
                  icon={<Power size={15} />}
                  label={t("appMount.toolbar.statusFilter")}
                  onClear={() => setStatusFilters([])}
                  onToggleValue={(value) =>
                    setStatusFilters((current) =>
                      toggleFilterValue(current, value),
                    )
                  }
                  options={profileStatusOptions}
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
                    { label: t("toolbar.sort.name"), value: "name" },
                    {
                      label: t("appMount.toolbar.sort.appKind"),
                      value: "app-kind",
                    },
                    {
                      label: t("appMount.toolbar.sort.mountedCount"),
                      value: "mounted-count",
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
          onQueryChange={setQuery}
          onViewModeChange={setViewMode}
          query={query}
          searchPlaceholder={t("appMount.searchPlaceholder")}
          searchSubmitLabel={t("appMount.searchSubmit")}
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
      {!loading &&
      filteredProfiles.length > 0 &&
      viewMode === "columns" &&
      selectedProfile &&
      selectedScope ? (
        <AppMountColumnView
          appShortcuts={appShortcuts}
          backupTask={backupTask}
          busy={busy}
          mountStatusesByAssetId={mountStatusesByAssetId}
          onEditProfile={(profile) => {
            setDialogProfile(profile);
            setDialogOpen(true);
          }}
          onDeleteProfile={setDeletingProfile}
          onBackupSkill={handleBackupSkill}
          onMigrateToManifest={(profile) => {
            void handleMigrateTargetToManifest(profile);
          }}
          onReconcileTarget={(profile) => {
            void handleReconcileTarget(profile);
          }}
          onRevealPath={onRevealPath}
          onSelectProfile={setSelectedProfileId}
          onSelectScope={setSelectedScopeId}
          onSetSkillMountProfiles={onSetSkillMountProfiles}
          onToggleMount={onToggleMount}
          profiles={filteredProfiles}
          scopes={scopes}
          selectedProfile={selectedProfile}
          selectedScope={selectedScope}
          skillAssetById={skillAssetById}
          sourceById={sourceById}
        />
      ) : (
        <>
          <PrimaryScrollRestorer
            ready={!loading && filteredProfiles.length > 0}
            resetKey={`mounts-${viewMode}`}
            scrollElementRef={scrollRef}
            targetScrollTop={initialScrollTop}
          />
          <RenderSafeScrollSurface
            aria-label={t("appMount.page.title")}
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
            ) : filteredProfiles.length === 0 ? (
              <FoundationEmptyState
                className="ui-empty-surface min-h-0 px-4 py-10 text-body-md"
                title={t("appMount.empty")}
              />
            ) : (
              <FoundationPanel
                className="ui-list-surface !gap-2 !p-2"
                padding="none"
                aria-label={t("appMount.page.title")}
              >
                {filteredProfiles.map((profile) => (
                  <AppMountRow
                    appShortcuts={appShortcuts}
                    backupTask={backupTask}
                    busy={busy}
                    expanded={expandedProfileIds.has(profile.id)}
                    key={profile.id}
                    mountStatusesByAssetId={mountStatusesByAssetId}
                    onDelete={() => setDeletingProfile(profile)}
                    onBackupSkill={handleBackupSkill}
                    onEdit={() => {
                      setDialogProfile(profile);
                      setDialogOpen(true);
                    }}
                    onMigrateToManifest={() => {
                      void handleMigrateTargetToManifest(profile);
                    }}
                    onReconcileTarget={() => {
                      void handleReconcileTarget(profile);
                    }}
                    onReveal={() => onRevealPath(profile.target_paths[0] ?? "")}
                    onSetSkillMountProfiles={onSetSkillMountProfiles}
                    onToggleExpanded={() => toggleExpanded(profile.id)}
                    onToggleMount={onToggleMount}
                    profile={profile}
                    scopes={scopes}
                    skillAssetById={skillAssetById}
                    sourceById={sourceById}
                  />
                ))}
              </FoundationPanel>
            )}
          </RenderSafeScrollSurface>
        </>
      )}

      <AppProfileDialog
        appShortcuts={appShortcuts}
        busy={busy}
        onClose={() => {
          setDialogOpen(false);
          setDialogProfile(null);
        }}
        onPickTargetPath={() =>
          selectTargetDirectory(t("appMount.dialog.pickTarget"))
        }
        onSubmit={handleSaveProfile}
        open={dialogOpen}
        profile={dialogProfile}
      />
      <SkillBackupLibraryDialog
        onClose={() => setBackupDialogOpen(false)}
        onSaved={onCatalogRefresh}
        open={backupDialogOpen}
      />
      <ConfirmDialog
        busy={busy}
        confirmLabel={t("common.delete")}
        message={
          deletingProfile
            ? t("appMount.deleteDialog.message", { name: deletingProfile.name })
            : ""
        }
        onClose={() => setDeletingProfile(null)}
        onConfirm={() =>
          deletingProfile && void handleDeleteProfile(deletingProfile)
        }
        open={Boolean(deletingProfile)}
        title={t("appMount.deleteDialog.title")}
        tone="danger"
      >
        <FoundationPanel
          className="text-body-sm text-on-surface-variant"
          padding="sm"
          variant="muted"
        >
          {deletingProfile && isDefaultAppProfileId(deletingProfile.id)
            ? t("appMount.deleteDialog.defaultDetail")
            : t("appMount.deleteDialog.detail")}
        </FoundationPanel>
      </ConfirmDialog>
      <ConfirmDialog
        busy={busy}
        confirmLabel={t("common.save")}
        message={
          pendingDefaultPathChange
            ? t("appMount.pathChangeDialog.message", {
                name: pendingDefaultPathChange.editingProfile.name,
              })
            : ""
        }
        onClose={() => setPendingDefaultPathChange(null)}
        onConfirm={() => {
          if (!pendingDefaultPathChange) {
            return;
          }
          void handleSaveProfile(
            pendingDefaultPathChange.values,
            pendingDefaultPathChange.editingProfile,
            {
              confirmedDefaultPathChange: true,
            },
          );
          setPendingDefaultPathChange(null);
        }}
        open={Boolean(pendingDefaultPathChange)}
        title={t("appMount.pathChangeDialog.title")}
      >
        <FoundationPanel
          className="text-body-sm text-on-surface-variant"
          padding="sm"
          variant="muted"
        >
          {pendingDefaultPathChange
            ? t("appMount.pathChangeDialog.detail", {
                nextPath: abbreviateHomePath(
                  pendingDefaultPathChange.values.targetPath.trim(),
                ),
                previousPath: displayProfilePath(
                  pendingDefaultPathChange.editingProfile,
                ),
              })
            : ""}
        </FoundationPanel>
      </ConfirmDialog>
    </WorkspacePageShell>
  );
}

function AppMountRow({
  appShortcuts,
  backupTask,
  busy,
  expanded,
  mountStatusesByAssetId,
  onBackupSkill,
  onDelete,
  onEdit,
  onMigrateToManifest,
  onReconcileTarget,
  onReveal,
  onSetSkillMountProfiles,
  onToggleExpanded,
  onToggleMount,
  profile,
  scopes,
  skillAssetById,
  sourceById,
}: {
  appShortcuts: AppShortcut[];
  backupTask: SkillBackupTaskSnapshot | null;
  busy: boolean;
  expanded: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onBackupSkill: (asset: Asset) => Promise<void>;
  onDelete: () => void;
  onEdit: () => void;
  onMigrateToManifest?: () => void;
  onReconcileTarget?: () => void;
  onReveal: () => void;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleExpanded: () => void;
  onToggleMount: (assetId: string, profileId: string) => void | Promise<void>;
  profile: TargetProfile;
  scopes: MountScope[];
  skillAssetById: Map<string, Asset>;
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();
  const skillAssets = [...skillAssetById.values()];
  const counts = getProfileMountCounts(
    profile.id,
    skillAssets,
    mountStatusesByAssetId,
  );
  const shortcut = shortcutForProfile(profile, appShortcuts);
  const summaryState =
    counts.conflict > 0
      ? "conflict"
      : counts.broken > 0
        ? "broken"
        : counts.mounted > 0
          ? "mounted"
          : "not_mounted";
  const defaultApp = isDefaultAppProfileId(profile.id);
  const profileStatuses = [...mountStatusesByAssetId.values()]
    .flat()
    .filter((status) => status.profile_id === profile.id);
  const hasDrift =
    counts.conflict + counts.broken > 0 ||
    profileStatuses.some((status) => Boolean(status.drift_reason));

  return (
    <article
      className={clsx("ui-list-row", expanded && "mount-expanded")}
      data-expanded={expanded}
    >
      <div className="grid min-h-20 grid-cols-[minmax(0,1fr)_auto] items-center gap-4 px-4 py-3.5 hover:bg-theme-card-header/70 max-[860px]:grid-cols-1">
        <div className="flex min-w-0 items-start gap-3">
          <span
            className={clsx(
              APP_SHORTCUT_ICON_FRAME_CLASS,
              "size-10 shrink-0 text-[13px] font-bold",
            )}
            style={{
              backgroundColor: `${shortcut.accentColor}18`,
              borderColor: `${shortcut.accentColor}66`,
              color: shortcut.accentColor,
            }}
          >
            <AppShortcutIconForShortcut
              className="size-5"
              shortcut={shortcut}
            />
          </span>
          <div className="min-w-0">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <TruncatedText
                as="h3"
                className="font-mono text-code-md font-semibold text-on-surface"
              >
                {profile.name}
              </TruncatedText>
              <Badge tone="neutral">{profile.app_kind}</Badge>
              <Badge
                emphasis={profile.enabled ? "default" : "subtle"}
                tone={profile.enabled ? "create" : "neutral"}
              >
                {profile.enabled
                  ? t("appMount.status.enabled")
                  : t("appMount.status.disabled")}
              </Badge>
              <MountStatePill compact state={summaryState} />
              <TargetStrategyBadges compact profile={profile} />
            </div>
            <button
              aria-label={t("appMount.action.reveal")}
              className="mt-2 block max-w-full text-left font-mono text-body-sm text-on-surface-variant transition-colors hover:text-primary"
              onClick={onReveal}
              type="button"
            >
              <TruncatedText>{displayProfilePath(profile)}</TruncatedText>
            </button>
            <TargetProjectionPathLine profile={profile} />
            {(onMigrateToManifest || onReconcileTarget) && (
              <div className="mt-2">
                <TargetLifecycleActions
                  busy={busy}
                  hasDrift={hasDrift}
                  onMigrateToManifest={onMigrateToManifest}
                  onReconcileTarget={onReconcileTarget}
                  profile={profile}
                  statuses={profileStatuses}
                />
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-end gap-3 max-[860px]:justify-start">
          <MountCountBadge
            count={counts.mounted}
            label={t("appMount.metric.mounted")}
            total={counts.total}
          />
          <MountCountBadge
            count={counts.conflict + counts.broken}
            label={t("appMount.metric.issues")}
            total={counts.total}
          />
          <IconAction
            disabled={busy}
            label={t("appMount.action.edit")}
            onClick={onEdit}
          >
            <Pencil size={16} />
          </IconAction>
          <IconAction label={t("appMount.action.reveal")} onClick={onReveal}>
            <FolderOpen size={16} />
          </IconAction>
          <IconAction
            danger
            disabled={busy || defaultApp}
            label={t("appMount.action.delete")}
            onClick={onDelete}
          >
            <Trash2 size={16} />
          </IconAction>
          <IconAction
            label={t(
              expanded ? "appMount.action.collapse" : "appMount.action.expand",
            )}
            onClick={onToggleExpanded}
          >
            {expanded ? <ChevronDown size={17} /> : <ChevronRight size={17} />}
          </IconAction>
        </div>
      </div>

      {expanded && (
        <div className="ui-list-row-detail p-4">
          <AppMountWorkbench
            appShortcuts={appShortcuts}
            backupTask={backupTask}
            busy={busy}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onBackupSkill={onBackupSkill}
            onSetSkillMountProfiles={onSetSkillMountProfiles}
            onToggleMount={onToggleMount}
            profile={profile}
            scopes={scopes}
            skillAssetById={skillAssetById}
            sourceById={sourceById}
          />
        </div>
      )}
    </article>
  );
}

interface AppProfileDialogValues {
  accentColor: string;
  appKind: AppKind;
  displayIcon: string;
  enabled: boolean;
  name: string;
  shortcutEnabled: boolean;
  targetPath: string;
}

function AppProfileDialog({
  appShortcuts,
  busy,
  onClose,
  onPickTargetPath,
  onSubmit,
  open,
  profile,
}: {
  appShortcuts: AppShortcut[];
  busy: boolean;
  onClose: () => void;
  onPickTargetPath: () => Promise<string | null>;
  onSubmit: (
    values: AppProfileDialogValues,
    editingProfile: TargetProfile | null,
  ) => Promise<void>;
  open: boolean;
  profile: TargetProfile | null;
}) {
  const { t } = useI18n();
  const formId = useId();
  const shortcut = profile
    ? (appShortcuts.find((candidate) => candidate.profileId === profile.id) ??
      null)
    : null;
  const [values, setValues] = useState<AppProfileDialogValues>(() =>
    initialDialogValues(profile, shortcut),
  );
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    if (open) {
      setValues(initialDialogValues(profile, shortcut));
      setPicking(false);
    }
  }, [open, profile, shortcut]);

  if (!open) {
    return null;
  }

  function updateValue<Key extends keyof AppProfileDialogValues>(
    key: Key,
    value: AppProfileDialogValues[Key],
  ) {
    setValues((current) => ({ ...current, [key]: value }));
  }

  async function handlePickTargetPath() {
    setPicking(true);
    try {
      const selectedPath = await onPickTargetPath();
      if (selectedPath) {
        updateValue("targetPath", abbreviateHomePath(selectedPath));
      }
    } finally {
      setPicking(false);
    }
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await onSubmit(values, profile);
  }

  return (
    <DialogFrame
      busy={busy}
      closeLabel={t("appMount.dialog.close")}
      contentClassName="p-0"
      footer={
        <>
          <Button
            disabled={busy}
            onClick={onClose}
            type="button"
            variant="outline"
          >
            {t("appMount.dialog.cancel")}
          </Button>
          <Button
            disabled={busy || !values.name.trim() || !values.targetPath.trim()}
            form={formId}
            type="submit"
          >
            {busy ? t("appMount.dialog.saving") : t("appMount.dialog.save")}
          </Button>
        </>
      }
      icon={<Boxes size={18} />}
      iconClassName="border-status-update/25 bg-status-update/15 text-status-update"
      onClose={onClose}
      containerClassName="px-6 py-8"
      layer="base"
      size="lg"
      title={
        profile
          ? t("appMount.dialog.editTitle")
          : t("appMount.dialog.importTitle")
      }
    >
      <form
        className="px-5 py-5"
        id={formId}
        onSubmit={(event) => void handleSubmit(event)}
      >
        <div className="grid gap-4">
          <div className="grid grid-cols-[minmax(0,1fr)_12rem] gap-3 max-[720px]:grid-cols-1">
            <Field label={t("appMount.field.name")} required>
              <Input
                disabled={busy}
                onChange={(event) => updateValue("name", event.target.value)}
                placeholder={t("appMount.dialog.namePlaceholder")}
                value={values.name}
              />
            </Field>
            <Field label={t("appMount.field.appKind")}>
              <SimpleSelect
                disabled={busy}
                onChange={(val) => updateValue("appKind", val as AppKind)}
                options={appProfileKindOptions}
                size="sm"
                value={values.appKind}
              />
            </Field>
          </div>

          <Field label={t("appMount.field.targetPath")} required>
            <PathPickerInput
              disabled={busy}
              onChange={(event) =>
                updateValue("targetPath", event.target.value)
              }
              onPick={() => void handlePickTargetPath()}
              pickLabel={t("appMount.dialog.pickTarget")}
              picking={picking}
              placeholder={t("appMount.dialog.targetPlaceholder")}
              value={values.targetPath}
            />
          </Field>

          <div className="grid grid-cols-[minmax(0,1fr)_9rem] gap-3 max-[720px]:grid-cols-1">
            <Field label={t("appMount.field.displayIcon")}>
              <Input
                disabled={busy}
                maxLength={48}
                onChange={(event) =>
                  updateValue("displayIcon", event.target.value)
                }
                placeholder={t("appMount.dialog.iconPlaceholder")}
                value={values.displayIcon}
              />
            </Field>
            <Field label={t("appMount.field.accentColor")}>
              <div className="flex gap-2">
                <Input
                  aria-label={t("appMount.field.accentColor")}
                  className="w-12 px-1"
                  disabled={busy}
                  onChange={(event) =>
                    updateValue("accentColor", event.target.value)
                  }
                  type="color"
                  value={values.accentColor}
                />
                <Input
                  className="min-w-0 flex-1 font-mono"
                  disabled={busy}
                  onChange={(event) =>
                    updateValue("accentColor", event.target.value)
                  }
                  value={values.accentColor}
                />
              </div>
            </Field>
          </div>

          <ToggleRow
            checked={values.enabled}
            disabled={busy}
            label={t("appMount.field.enabled")}
            onChange={(checked) => updateValue("enabled", checked)}
          />
          <ToggleRow
            checked={values.shortcutEnabled}
            disabled={busy}
            label={t("appMount.field.shortcutEnabled")}
            onChange={(checked) => updateValue("shortcutEnabled", checked)}
          />
        </div>
      </form>
    </DialogFrame>
  );
}

function initialDialogValues(
  profile: TargetProfile | null,
  shortcut: AppShortcut | null,
): AppProfileDialogValues {
  const defaultShortcut = profile ? defaultAppShortcut(profile) : null;
  return {
    accentColor:
      shortcut?.accentColor ??
      defaultShortcut?.accentColor ??
      DEFAULT_ENTITY_ACCENT_HEX,
    appKind: profile?.app_kind ?? "custom",
    displayIcon: shortcut?.displayIcon ?? defaultShortcut?.displayIcon ?? "",
    enabled: profile?.enabled ?? true,
    name: profile?.name ?? "",
    shortcutEnabled: shortcut?.enabled ?? true,
    targetPath: profile ? displayProfilePath(profile) : "",
  };
}

function filterAndSortProfiles({
  appKindFilters,
  mountStatusesByAssetId,
  profiles,
  query,
  skillAssets,
  sortBy,
  sortDirection,
  statusFilters,
}: {
  appKindFilters: AppKind[];
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  profiles: TargetProfile[];
  query: string;
  skillAssets: Asset[];
  sortBy: ProfileSortBy;
  sortDirection: "asc" | "desc";
  statusFilters: ProfileStatusFilter[];
}) {
  const appKindSet = new Set(appKindFilters);
  const statusSet = new Set(statusFilters);

  return profiles
    .filter((profile) => {
      if (appKindSet.size > 0 && !appKindSet.has(profile.app_kind)) {
        return false;
      }
      if (
        statusSet.size > 0 &&
        !(
          (statusSet.has("enabled") && profile.enabled) ||
          (statusSet.has("disabled") && !profile.enabled)
        )
      ) {
        return false;
      }
      if (!query) {
        return true;
      }

      return [
        profile.name,
        profile.id,
        profile.app_kind,
        profile.target_paths.join(" "),
        displayProfilePath(profile),
        (profile.display_target_paths ?? []).join(" "),
      ]
        .join(" ")
        .toLowerCase()
        .includes(query);
    })
    .sort((left, right) =>
      compareProfiles(
        left,
        right,
        sortBy,
        sortDirection,
        skillAssets,
        mountStatusesByAssetId,
      ),
    );
}

function compareProfiles(
  left: TargetProfile,
  right: TargetProfile,
  sortBy: ProfileSortBy,
  sortDirection: "asc" | "desc",
  skillAssets: Asset[],
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>,
) {
  const direction = sortDirection === "asc" ? 1 : -1;
  let primary = 0;

  if (sortBy === "app-kind") {
    primary = left.app_kind.localeCompare(right.app_kind);
  } else if (sortBy === "mounted-count") {
    primary =
      getProfileMountCounts(left.id, skillAssets, mountStatusesByAssetId)
        .mounted -
      getProfileMountCounts(right.id, skillAssets, mountStatusesByAssetId)
        .mounted;
  } else {
    primary = left.name.localeCompare(right.name);
  }

  if (primary !== 0) {
    return primary * direction;
  }

  return left.name.localeCompare(right.name) || left.id.localeCompare(right.id);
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

function buildMountScopes({
  groups,
  skillAssetById,
  sources,
  t,
}: {
  groups: AssetGroupDetail[];
  skillAssetById: Map<string, Asset>;
  sources: Source[];
  t: (key: TranslationKey, params?: Record<string, string | number>) => string;
}): MountScope[] {
  const sourceScopes = sources.map((source) => {
    const assetIds = [...skillAssetById.values()]
      .filter((asset) => asset.source_id === source.id)
      .map((asset) => asset.id);
    return {
      assetIds,
      blockedReason: isDirectMountBlockedSource(source)
        ? t("mount.blockedAppSource")
        : undefined,
      description: abbreviateHomePath(source.root_path),
      id: `source:${source.id}`,
      kind: "source" as const,
      name: source.name,
    };
  });
  const groupScopes = groups.map((detail) => ({
    assetIds: groupMemberAssetIds(detail).filter((assetId) =>
      skillAssetById.has(assetId),
    ),
    description: detail.group.description ?? t("group.noDescription"),
    id: `group:${detail.group.id}`,
    kind: "group" as const,
    name: detail.group.name,
  }));

  return [...sourceScopes, ...groupScopes].filter(
    (scope) => scope.assetIds.length > 0,
  );
}

function MountCountBadge({
  count,
  label,
  total,
}: {
  count: number;
  label: string;
  total: number;
}) {
  return (
    <span className="inline-flex h-9 items-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-3 text-body-sm text-on-surface-variant">
      <span>{label}</span>
      <strong className="font-mono text-code-md text-primary">
        {count}/{total}
      </strong>
    </span>
  );
}

function IconAction({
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

function ToggleRow({
  checked,
  disabled,
  label,
  onChange,
}: {
  checked: boolean;
  disabled: boolean;
  label: string;
  onChange: (checked: boolean) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-4 rounded-xl border border-theme-control-border bg-theme-control/70 px-3 py-3">
      <span className="text-body-sm text-on-surface">{label}</span>
      <Switch
        aria-label={label}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
      />
    </div>
  );
}

function Field({
  children,
  label,
  required = false,
}: {
  children: ReactNode;
  label: string;
  required?: boolean;
}) {
  return (
    <label className="grid gap-1.5">
      <span className="text-body-sm font-medium text-on-surface-variant">
        {label}
        {required && <span className="text-status-remove"> *</span>}
      </span>
      {children}
    </label>
  );
}
