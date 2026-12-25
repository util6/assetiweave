import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { fallbackAssets } from "../../mock/catalog";
import type {
  AppErrorView,
  AppOverview,
  Asset,
  AssetKind,
  SkillBackupSettings,
  SkillDoctorReport,
} from "../../types";
import type {
  SkillInvocationStatsSummary,
  SkillLocalPathRemappingEntry,
} from "../../types/skillInvocations";
import { isTauriRuntime } from "../runtime";
import { getStoredFallbackProfiles } from "./shared";

export async function getOverview(): Promise<AppOverview> {
  try {
    return await invoke<AppOverview>("get_app_overview");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      source_count: 2,
      asset_count: fallbackAssets.length,
      profile_count: getStoredFallbackProfiles().length,
      last_scan_status: "preview",
    };
  }
}

export async function listAssets(kind?: AssetKind): Promise<Asset[]> {
  try {
    return await invoke<Asset[]>("list_assets", { kind: kind ?? null });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return kind
      ? fallbackAssets.filter((asset) => asset.kind === kind)
      : fallbackAssets;
  }
}

export async function getSkillInvocationStats(): Promise<SkillInvocationStatsSummary> {
  try {
    return await invoke<SkillInvocationStatsSummary>(
      "get_skill_invocation_stats",
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      by_skill_id: {},
      total_turn_invocations: 0,
      total_invoked_skills: 0,
    };
  }
}

export async function listSkillLocalPathRemappings(): Promise<
  SkillLocalPathRemappingEntry[]
> {
  try {
    return await invoke<SkillLocalPathRemappingEntry[]>(
      "list_skill_local_path_remappings",
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function saveSkillLocalPathRemapping(
  rawPath: string,
  targetSkillId: string,
): Promise<SkillLocalPathRemappingEntry> {
  return invoke<SkillLocalPathRemappingEntry>(
    "save_skill_local_path_remapping",
    {
      rawPath,
      targetSkillId,
    },
  );
}

export async function deleteSkillLocalPathRemapping(
  rawPath: string,
): Promise<boolean> {
  return invoke<boolean>("delete_skill_local_path_remapping", {
    rawPath,
  });
}

export async function listSourceAssets(kind?: AssetKind): Promise<Asset[]> {
  try {
    return await invoke<Asset[]>("list_source_assets", { kind: kind ?? null });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return kind
      ? fallbackAssets.filter((asset) => asset.kind === kind)
      : fallbackAssets;
  }
}

export async function getSkillBackupSettings(): Promise<SkillBackupSettings> {
  try {
    return await invoke<SkillBackupSettings>("get_skill_backup_settings");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return {
      root_path: "~/.assetiweave/skills",
      expanded_root_path: "~/.assetiweave/skills",
      default_root_path: "~/.assetiweave/skills",
      is_default_root: true,
      exists: true,
    };
  }
}

export async function updateSkillBackupSettings(
  rootPath: string,
  migrate = true,
): Promise<SkillBackupSettings> {
  return await invoke<SkillBackupSettings>("update_skill_backup_settings", {
    root_path: rootPath,
    migrate,
  });
}

export async function backupSkill(assetId: string): Promise<Asset> {
  return await invoke<Asset>("backup_skill", { assetId });
}

export async function backupSkills(assetIds: string[]): Promise<Asset[]> {
  const backedUpAssets: Asset[] = [];
  const uniqueAssetIds = [...new Set(assetIds)];
  for (const assetId of uniqueAssetIds) {
    backedUpAssets.push(await backupSkill(assetId));
  }
  return backedUpAssets;
}

export type SkillBackupTaskStatus = "running" | "completed" | "failed";

export interface SkillBackupTaskError {
  asset_id: string | null;
  error: AppErrorView;
}

export interface SkillBackupTaskSnapshot {
  id: string;
  status: SkillBackupTaskStatus;
  asset_ids: string[];
  total_count: number;
  completed_count: number;
  failed_count: number;
  current_asset_id: string | null;
  started_at: string;
  finished_at: string | null;
  assets: Asset[];
  errors: SkillBackupTaskError[];
  error: AppErrorView | null;
}

const SKILL_BACKUP_TASK_UPDATED_EVENT = "skill-backup-task-updated";

export async function startSkillBackupTask(
  assetIds: string[],
): Promise<SkillBackupTaskSnapshot> {
  const uniqueAssetIds = [
    ...new Set(assetIds.map((assetId) => assetId.trim()).filter(Boolean)),
  ];
  if (uniqueAssetIds.length === 0) {
    throw new Error("At least one Skill asset id is required");
  }

  try {
    return await invoke<SkillBackupTaskSnapshot>("backup_skills", {
      assetIds: uniqueAssetIds,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const timestamp = new Date().toISOString();
    return {
      id: `browser-skill-backup-${Date.now()}`,
      status: "completed",
      asset_ids: uniqueAssetIds,
      total_count: uniqueAssetIds.length,
      completed_count: uniqueAssetIds.length,
      failed_count: 0,
      current_asset_id: null,
      started_at: timestamp,
      finished_at: timestamp,
      assets: [],
      errors: [],
      error: null,
    };
  }
}

export async function getSkillBackupTask(): Promise<SkillBackupTaskSnapshot | null> {
  try {
    return await invoke<SkillBackupTaskSnapshot | null>(
      "get_skill_backup_task",
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return null;
  }
}

export function subscribeSkillBackupTasks(
  listener: (snapshot: SkillBackupTaskSnapshot) => void,
) {
  if (!isTauriRuntime()) {
    return Promise.resolve(() => undefined);
  }
  return listen<SkillBackupTaskSnapshot>(
    SKILL_BACKUP_TASK_UPDATED_EVENT,
    (event) => {
      listener(event.payload);
    },
  );
}

export async function updateAssetDescription(
  assetId: string,
  description: string | null,
): Promise<Asset> {
  try {
    return await invoke<Asset>("update_asset_description", {
      assetId,
      description,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const asset = fallbackAssets.find((candidate) => candidate.id === assetId);
    if (!asset) {
      throw new Error(`asset not found: ${assetId}`);
    }
    return {
      ...asset,
      description,
      updated_at: new Date().toISOString(),
    };
  }
}

export async function deleteAsset(
  assetId: string,
  unmount = false,
): Promise<Asset> {
  try {
    return await invoke<Asset>("delete_asset", { assetId, unmount });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const asset = fallbackAssets.find((candidate) => candidate.id === assetId);
    if (!asset) {
      throw new Error(`asset not found: ${assetId}`);
    }
    return asset;
  }
}

export async function diagnoseSkillHealth(): Promise<SkillDoctorReport> {
  try {
    return await invoke<SkillDoctorReport>("diagnose_skill_health");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      healthy: true,
      issueCount: 0,
      errorCount: 0,
      warningCount: 0,
      checkedTargets: getStoredFallbackProfiles().length,
      checkedSources: 0,
      checkedSkills: fallbackAssets.length,
      issues: [],
    };
  }
}
