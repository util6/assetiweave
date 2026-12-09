import { useEffect, useMemo, useRef, useState } from "react";
import { useCatalogTasks } from "../../app/backgroundTasks/CatalogTaskProvider";
import {
  notify,
  STARTUP_NOTIFICATION_ID,
} from "../../store/notifications/notificationStore";
import {
  applySkillGroupExclusiveMount,
  applySkillGroupMount,
  previewSkillGroupExclusiveMount,
  revealPath,
  type BatchMountTaskSnapshot,
} from "../../services/catalog";
import { isTauriRuntime } from "../../services/runtime";
import { useAppSettings } from "../../store/settings/useAppSettings";
import { useTenantController } from "../tenants/useTenantController";
import {
  countAssetsForProfileState,
  countMountedAssetsForProfile,
  summarizeMountStatusRefresh,
} from "../../utils/mountState";
import { buildAssetMountNotification } from "../../utils/mountNotifications";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { useAssetFilter } from "./useAssetFilter";
import { useCatalogData } from "./useCatalogData";
import { useCatalogOperations } from "./useCatalogOperations";
import { useExpandedAssets } from "./useExpandedAssets";
import { useMountSelection } from "./useMountSelection";

export function useCatalogController() {
  const { settings } = useAppSettings();
  const { batchMount, sourceScan, startBatchMount, startSourceScan } =
    useCatalogTasks();
  const catalogData = useCatalogData();
  const operations = useCatalogOperations(
    catalogData.refreshOverview,
    catalogData.activeAssetKind,
    startSourceScan,
    sourceScan,
  );
  const tenantController = useTenantController({
    onTenantChanged: async () => {
      await catalogData.reloadCatalogData();
      setQuery("");
    },
  });
  const { expandedIds, toggleAsset } = useExpandedAssets();
  const { setMountProfiles, toggleMountProfile } = useMountSelection(
    catalogData.assetMountStatuses,
    catalogData.applyAssetMountStatus,
    startBatchMount,
  );
  const refreshedBatchTaskRef = useRef<string | null>(null);
  const pendingBatchTasksRef = useRef(new Map<string, string>());
  const latestBatchMountRef = useRef<BatchMountTaskSnapshot | null>(batchMount);
  latestBatchMountRef.current = batchMount;
  const [query, setQuery] = useState("");
  const [refreshingMountStatus, setRefreshingMountStatus] = useState(false);
  const startupNotificationEmittedRef = useRef(false);
  const assetFilterOptions = useMemo(
    () => ({
      kindFilters: [],
      query,
      sortBy: "created" as const,
      sortDirection: "desc" as const,
      sourceFilters: [],
    }),
    [query],
  );
  const filteredAssets = useAssetFilter(catalogData.assets, assetFilterOptions);
  const assetById = useMemo(
    () => new Map(catalogData.assets.map((asset) => [asset.id, asset])),
    [catalogData.assets],
  );
  const sourceById = useMemo(
    () => new Map(catalogData.sources.map((source) => [source.id, source])),
    [catalogData.sources],
  );

  useEffect(() => {
    if (!settings.showStartupNotification) {
      notify.dismiss(STARTUP_NOTIFICATION_ID);
      return;
    }
    if (!startupNotificationEmittedRef.current) {
      startupNotificationEmittedRef.current = true;
      notify.show({
        id: STARTUP_NOTIFICATION_ID,
        dedupeKey: STARTUP_NOTIFICATION_ID,
        tone: "success",
        messageKey: "notification.ready",
      });
    }
  }, [settings.showStartupNotification]);

  useEffect(() => {
    if (
      !batchMount ||
      (batchMount.status !== "completed" &&
        batchMount.status !== "failed" &&
        batchMount.status !== "cancelled")
    ) {
      return;
    }
    if (refreshedBatchTaskRef.current === batchMount.id) {
      return;
    }
    const profileId = pendingBatchTasksRef.current.get(batchMount.id);
    if (!profileId) {
      return;
    }
    refreshedBatchTaskRef.current = batchMount.id;
    pendingBatchTasksRef.current.delete(batchMount.id);
    void settleBatchMount(profileId);
  }, [batchMount, catalogData.refreshMountState]);

  async function settleBatchMount(profileId: string) {
    try {
      await catalogData.refreshMountState();
    } catch (error) {
      notify.show({
        id: `mount-batch-error-${profileId}-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.failed",
        messageParams: { message: errorMessage(error) },
      });
    }
  }

  function registerPendingBatchMount(
    task: BatchMountTaskSnapshot,
    profileId: string,
  ) {
    pendingBatchTasksRef.current.set(task.id, profileId);
    const latest = latestBatchMountRef.current;
    const terminal = isTerminalBatchMount(task)
      ? task
      : latest?.id === task.id && isTerminalBatchMount(latest)
        ? latest
        : null;
    if (!terminal || refreshedBatchTaskRef.current === task.id) {
      return;
    }
    refreshedBatchTaskRef.current = task.id;
    pendingBatchTasksRef.current.delete(task.id);
    void settleBatchMount(profileId);
  }

  async function refreshMountStatus() {
    if (refreshingMountStatus) {
      return;
    }

    setRefreshingMountStatus(true);
    notify.show({
      id: `mount-status-refreshing-${Date.now()}`,
      tone: "info",
      messageKey: "mount.notification.refreshingStatus",
    });

    try {
      const statuses = await catalogData.refreshCatalogAndMountState();
      const summary = summarizeMountStatusRefresh(statuses);
      notify.show({
        id: `mount-status-refreshed-${Date.now()}`,
        tone: summary.issueCount > 0 ? "warning" : "success",
        messageKey: "mount.notification.statusRefreshed",
        messageParams: {
          count: summary.total,
          mounted: summary.mounted,
          issues: summary.issueCount,
        },
      });
    } catch (error) {
      notify.show({
        id: `mount-status-refresh-error-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.statusRefreshFailed",
        messageParams: { message: errorMessage(error) },
      });
    } finally {
      setRefreshingMountStatus(false);
    }
  }

  async function toggleMount(assetId: string, profileId: string) {
    const asset = assetById.get(assetId);
    if (
      isDirectMountBlockedSource(
        asset ? sourceById.get(asset.source_id) : undefined,
      )
    ) {
      return;
    }

    try {
      await toggleMountProfile(assetId, profileId);
      const refreshedStatuses = await catalogData.refreshMountState();
      const mountNotification = buildAssetMountNotification({
        assetId,
        assetName: asset?.name ?? assetId,
        profileId,
        profileName: getProfileName(profileId, catalogData.profiles),
        statuses: refreshedStatuses,
      });
      notify.show({
        id: `mount-sync-${assetId}-${profileId}-${Date.now()}`,
        ...mountNotification,
      });
    } catch (error) {
      await catalogData.refreshMountState().catch(() => undefined);
      notify.show({
        id: `mount-error-${assetId}-${profileId}-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.failed",
        messageParams: { message: errorMessage(error) },
      });
    }
  }

  async function setMountProfilesBatch(
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) {
    const mountableAssetIds = assetIds.filter((assetId) => {
      const asset = assetById.get(assetId);
      return (
        asset && !isDirectMountBlockedSource(sourceById.get(asset.source_id))
      );
    });
    if (mountableAssetIds.length === 0) {
      return;
    }

    try {
      const task = await setMountProfiles(
        mountableAssetIds,
        profileId,
        enabled,
      );
      if (task) {
        registerPendingBatchMount(task, profileId);
        return;
      }
      const refreshedStatuses = await catalogData.refreshMountState();
      notify.show({
        id: `mount-batch-sync-${profileId}-${Date.now()}`,
        tone: "success",
        messageKey: enabled
          ? "mount.notification.batchMountedProfile"
          : "mount.notification.batchUnmountedProfile",
        messageParams: {
          count: countAssetsForProfileState(
            mountableAssetIds,
            refreshedStatuses,
            profileId,
            enabled ? "mounted" : "not_mounted",
          ),
          profile: getProfileName(profileId, catalogData.profiles),
          mounted: countMountedAssetsForProfile(refreshedStatuses, profileId),
        },
      });
    } catch (error) {
      await catalogData.refreshMountState().catch(() => undefined);
      notify.show({
        id: `mount-batch-error-${profileId}-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.failed",
        messageParams: { message: errorMessage(error) },
      });
    }
  }

  async function setGroupMountProfile(
    groupId: string,
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) {
    if (assetIds.length === 0) {
      return;
    }

    try {
      if (isTauriRuntime()) {
        const task = await startBatchMount({
          mode: "group",
          groupId,
          profileId,
          enabled,
        });
        registerPendingBatchMount(task, profileId);
        return;
      }

      const mountableAssetIds = assetIds.filter((assetId) => {
        const asset = assetById.get(assetId);
        return (
          asset && !isDirectMountBlockedSource(sourceById.get(asset.source_id))
        );
      });
      if (mountableAssetIds.length === 0) {
        return;
      }

      await setMountProfiles(mountableAssetIds, profileId, enabled);
      const refreshedStatuses = await catalogData.refreshMountState();
      notify.show({
        id: `mount-group-preview-sync-${groupId}-${profileId}-${Date.now()}`,
        tone: "success",
        messageKey: enabled
          ? "group.mount.resultMounted"
          : "group.mount.resultUnmounted",
        messageParams: {
          updated: countAssetsForProfileState(
            mountableAssetIds,
            refreshedStatuses,
            profileId,
            enabled ? "mounted" : "not_mounted",
          ),
          profile: getProfileName(profileId, catalogData.profiles),
          mounted: countMountedAssetsForProfile(refreshedStatuses, profileId),
          errors: 0,
        },
      });
    } catch (error) {
      await catalogData.refreshMountState().catch(() => undefined);
      notify.show({
        id: `mount-group-error-${groupId}-${profileId}-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.failed",
        messageParams: { message: errorMessage(error) },
      });
      throw error;
    }
  }

  async function previewGroupExclusiveMount(
    groupIds: string[],
    profileId: string,
  ) {
    return previewSkillGroupExclusiveMount({
      group_ids: groupIds,
      profile_id: profileId,
      mount_selected: true,
      dry_run: true,
    });
  }

  async function applyGroupExclusiveMount(
    groupIds: string[],
    profileId: string,
  ) {
    try {
      if (isTauriRuntime()) {
        const task = await startBatchMount({
          mode: "exclusive",
          groupIds,
          profileId,
        });
        registerPendingBatchMount(task, profileId);
        return;
      }
      const result = await applySkillGroupExclusiveMount({
        group_ids: groupIds,
        profile_id: profileId,
        mount_selected: true,
        dry_run: false,
      });
      const refreshedStatuses = await catalogData.refreshMountState();
      notify.show({
        id: `mount-group-exclusive-sync-${profileId}-${Date.now()}`,
        tone:
          result.errors.length > 0 || result.skipped_count > 0
            ? "warning"
            : "success",
        messageKey: "group.exclusive.result",
        messageParams: {
          profile: getProfileName(profileId, catalogData.profiles),
          keep: result.keep_count,
          mount: result.mount_count,
          unmount: result.unmount_count,
          mounted: countMountedAssetsForProfile(refreshedStatuses, profileId),
          skipped: result.skipped_count + result.errors.length,
        },
      });
    } catch (error) {
      await catalogData.refreshMountState().catch(() => undefined);
      notify.show({
        id: `mount-group-exclusive-error-${profileId}-${Date.now()}`,
        tone: "error",
        messageKey: "mount.notification.failed",
        messageParams: { message: errorMessage(error) },
      });
      throw error;
    }
  }

  return {
    ...catalogData,
    ...operations,
    expandedIds,
    filteredAssets,
    query,
    refreshingMountStatus,
    revealPath,
    applyGroupExclusiveMount,
    previewGroupExclusiveMount,
    refreshMountStatus,
    setGroupMountProfile,
    setMountProfiles: setMountProfilesBatch,
    setQuery,
    ...tenantController,
    toggleAsset,
    toggleMountProfile: toggleMount,
  };
}

export type CatalogController = ReturnType<typeof useCatalogController>;

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function getProfileName(
  profileId: string,
  profiles: { id: string; name: string }[],
) {
  return (
    profiles.find((profile) => profile.id === profileId)?.name ?? profileId
  );
}

function isTerminalBatchMount(task: BatchMountTaskSnapshot): boolean {
  return (
    task.status === "completed" ||
    task.status === "failed" ||
    task.status === "cancelled"
  );
}
