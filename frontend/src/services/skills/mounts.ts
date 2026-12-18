import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppErrorView,
  AssetMount,
  AssetMountStatus,
  AssetMountUpdateResult,
  DeploymentStrategy,
  MigrateTargetToManifestResult,
  TargetReconcileResult,
} from "../../types";
import { isTauriRuntime } from "../runtime";
import {
  getStoredFallbackMountStatuses,
  getStoredFallbackProfiles,
  setStoredFallbackMountStatus,
} from "./shared";

export async function listAssetMounts(assetId?: string): Promise<AssetMount[]> {
  try {
    return await invoke<AssetMount[]>("list_asset_mounts", { assetId });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function listAssetMountStatuses(
  assetId?: string,
): Promise<AssetMountStatus[]> {
  try {
    return await invoke<AssetMountStatus[]>("list_asset_mount_statuses", {
      assetId,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const statuses = getStoredFallbackMountStatuses();
    return assetId
      ? statuses.filter((status) => status.asset_id === assetId)
      : statuses;
  }
}

export async function refreshAssetMountStatuses(
  assetId?: string,
): Promise<AssetMountStatus[]> {
  try {
    return await invoke<AssetMountStatus[]>("refresh_asset_mount_statuses", {
      assetId: assetId ?? null,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const statuses = getStoredFallbackMountStatuses();
    return assetId
      ? statuses.filter((status) => status.asset_id === assetId)
      : statuses;
  }
}

export async function toggleAssetMount(
  assetId: string,
  profileId: string,
): Promise<AssetMount> {
  return await invoke<AssetMount>("toggle_asset_mount", { assetId, profileId });
}

export async function mountAssetMount(
  assetId: string,
  profileId: string,
): Promise<AssetMountUpdateResult> {
  try {
    return await invoke<AssetMountUpdateResult>("mount_asset_mount", {
      assetId,
      profileId,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return setStoredFallbackMountStatus(assetId, profileId, true);
  }
}

export async function unmountAssetMount(
  assetId: string,
  profileId: string,
): Promise<AssetMountUpdateResult> {
  try {
    return await invoke<AssetMountUpdateResult>("unmount_asset_mount", {
      assetId,
      profileId,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return setStoredFallbackMountStatus(assetId, profileId, false);
  }
}

export async function setAssetMount(
  assetId: string,
  profileId: string,
  enabled: boolean,
  strategy?: DeploymentStrategy,
): Promise<AssetMount> {
  return await invoke<AssetMount>("set_asset_mount", {
    assetId,
    profileId,
    enabled,
    strategy,
  });
}

export async function reconcileTarget(
  targetId?: string | null,
  dryRun = false,
): Promise<TargetReconcileResult[]> {
  try {
    return await invoke<TargetReconcileResult[]>("reconcile_target", {
      targetId: targetId ?? null,
      dryRun,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const profile = targetId
      ? getStoredFallbackProfiles().find((item) => item.id === targetId)
      : undefined;
    if (targetId && profile) {
      return [
        {
          target_id: profile.id,
          strategy: profile.deployment_strategy,
          dry_run: dryRun,
          manifest_path: profile.manifest_path ?? null,
          projection_path:
            profile.projection_path ?? profile.target_paths[0] ?? null,
          applied_count: 0,
          removed_count: 0,
          skipped_conflicts: [],
          changed: false,
        },
      ];
    }
    return [];
  }
}

export async function migrateTargetToManifest(
  targetId: string,
  dryRun = false,
): Promise<MigrateTargetToManifestResult> {
  try {
    return await invoke<MigrateTargetToManifestResult>(
      "migrate_target_to_manifest",
      {
        targetId,
        dryRun,
      },
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      target_id: targetId,
      dry_run: dryRun,
      manifest_path: "~/.gemini/config/skills.json",
      projection_path: "~/.assetiweave/projections/antigravity.skills.json",
      migrated_skills: [],
      removed_symlinks: [],
      skipped_entries: [],
      verified: true,
    };
  }
}

export interface BatchMountTaskSnapshot {
  id: string;
  status: "running" | "cancelling" | "completed" | "failed" | "cancelled";
  mode: "group" | "exclusive" | string;
  profile_id: string;
  progress: {
    phase: string;
    completed: number;
    total: number | null;
    current_id: string | null;
  };
  started_at: string;
  finished_at: string | null;
  result: unknown | null;
  error: AppErrorView | null;
}

const BATCH_MOUNT_TASK_UPDATED_EVENT = "batch-mount-task-updated";

export async function startBatchMount(params: {
  mode: "explicit" | "group" | "exclusive";
  groupId?: string;
  groupIds?: string[];
  assetIds?: string[];
  profileId: string;
  enabled?: boolean;
}): Promise<BatchMountTaskSnapshot> {
  return await invoke<BatchMountTaskSnapshot>("start_batch_mount", {
    mode: params.mode,
    groupId: params.groupId ?? null,
    groupIds: params.groupIds ?? null,
    assetIds: params.assetIds ?? null,
    profileId: params.profileId,
    enabled: params.enabled ?? null,
  });
}

export async function getBatchMountTask(
  taskId: string,
): Promise<BatchMountTaskSnapshot> {
  return await invoke<BatchMountTaskSnapshot>("get_batch_mount_task", {
    taskId,
  });
}

export async function listBatchMountTasks(): Promise<BatchMountTaskSnapshot[]> {
  return await invoke<BatchMountTaskSnapshot[]>("list_batch_mount_tasks");
}

export async function cancelBatchMount(
  taskId: string,
): Promise<BatchMountTaskSnapshot> {
  return await invoke<BatchMountTaskSnapshot>("cancel_batch_mount", { taskId });
}

export function subscribeBatchMountTasks(
  listener: (snapshot: BatchMountTaskSnapshot) => void,
) {
  return listen<BatchMountTaskSnapshot>(
    BATCH_MOUNT_TASK_UPDATED_EVENT,
    (event) => {
      listener(event.payload);
    },
  );
}
