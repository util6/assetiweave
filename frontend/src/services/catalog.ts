import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  fallbackAppShortcuts,
  fallbackAssets,
  fallbackNavigationModel,
  fallbackProfiles,
  fallbackSources,
  fallbackSkillGroups,
} from "../mock/catalog";
import { normalizeNavigationModelRoutes } from "../router/routes";
import type { NavigationModel } from "../router/types";
import type {
  ApplyAssetGroupMountResult,
  ApplySkillGroupExclusiveMountResult,
  AppErrorView,
  AppOverview,
  AppShortcut,
  Asset,
  AssetGroup,
  AssetGroupDetail,
  AssetGroupInput,
  AssetKind,
  AssetMount,
  AssetMountUpdateResult,
  AssetMountStatus,
  DeploymentStrategy,
  Source,
  SourceInput,
  SourceProbeResult,
  GitSourcePullItemResult,
  GitSourcePullTaskSnapshot,
  RemoteSkillAcquireTaskSnapshot,
  SkillAcquireResult,
  SkillBackupSettings,
  SkillRemoteSource,
  SkillSearchResult,
  SkillGroupExclusiveMountInput,
  SkillGroupExclusiveMountPreview,
  TargetProfile,
  TargetProfileInput,
} from "../types";
import type { TaskView } from "../types/taskCenter";

export type { GitSourcePullItemResult, GitSourcePullTaskSnapshot };
import {
  defaultAppShortcut,
  deriveProfileId,
  targetProfileFromInput,
} from "../utils/profile";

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

export async function searchSkills(
  query: string,
  limit = 8,
  provider = "github",
): Promise<SkillSearchResult> {
  const trimmedQuery = query.trim();
  if (!trimmedQuery) {
    throw new Error("Skill search query is required");
  }

  try {
    return await invoke<SkillSearchResult>("search_skills", {
      params: { query: trimmedQuery, provider, limit },
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return fallbackSkillSearch(trimmedQuery);
  }
}

export async function acquireSkill(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}): Promise<SkillAcquireResult> {
  const payload = skillAcquirePayload(params);

  try {
    let task = await startSkillAcquire(params);
    for (;;) {
      if (task.status === "completed" && task.result) {
        return task.result;
      }
      if (task.status === "failed" || task.status === "cancelled") {
        throw new Error(task.error?.message ?? "Skill acquire task failed");
      }
      await new Promise((resolve) => window.setTimeout(resolve, 150));
      const next = await getSkillAcquireTask(task.id);
      if (!next) {
        throw new Error("Skill acquire task disappeared");
      }
      task = next;
    }
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return fallbackSkillAcquire(payload);
  }
}

export async function startSkillAcquire(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}): Promise<RemoteSkillAcquireTaskSnapshot> {
  return await invoke<RemoteSkillAcquireTaskSnapshot>("start_skill_acquire", {
    params: skillAcquirePayload(params),
  });
}

export async function getSkillAcquireTask(
  taskId?: string,
): Promise<RemoteSkillAcquireTaskSnapshot | null> {
  return await invoke<RemoteSkillAcquireTaskSnapshot | null>(
    "get_skill_acquire_task",
    {
      taskId: taskId ?? null,
    },
  );
}

export async function listSkillAcquireTasks(): Promise<
  RemoteSkillAcquireTaskSnapshot[]
> {
  return await invoke<RemoteSkillAcquireTaskSnapshot[]>(
    "list_skill_acquire_tasks",
  );
}

export async function cancelSkillAcquireTask(
  taskId: string,
): Promise<RemoteSkillAcquireTaskSnapshot> {
  return await invoke<RemoteSkillAcquireTaskSnapshot>(
    "cancel_skill_acquire_task",
    { taskId },
  );
}

export function subscribeSkillAcquireTasks(
  listener: (snapshot: RemoteSkillAcquireTaskSnapshot) => void,
) {
  return listen<RemoteSkillAcquireTaskSnapshot>(
    "skill-remote://acquire-task-updated",
    (event) => {
      listener(event.payload);
    },
  );
}

function skillAcquirePayload(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}) {
  return {
    url: params.url,
    branch: params.branch?.trim() || null,
    path: params.path?.trim() || null,
    name: params.name?.trim() || null,
    dry_run: params.dryRun ?? false,
    yes: params.dryRun ? false : true,
  };
}

export async function listSkillRemoteSources(): Promise<SkillRemoteSource[]> {
  return await invoke<SkillRemoteSource[]>("list_skill_remote_sources");
}

export async function checkSkillRemoteSources(
  assetId?: string | null,
): Promise<SkillRemoteSource[]> {
  const trimmedAssetId = assetId?.trim();
  return await invoke<SkillRemoteSource[]>("check_skill_remote_sources", {
    params: trimmedAssetId ? { asset_id: trimmedAssetId } : {},
  });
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

export async function listSources(): Promise<Source[]> {
  try {
    return await invoke<Source[]>("list_sources");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return fallbackSources;
  }
}

export async function listSkillSources(): Promise<Source[]> {
  try {
    return await invoke<Source[]>("list_skill_sources");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return fallbackSources.filter((source) => source.scanner_kind === "skill");
  }
}

export async function createSource(source: SourceInput): Promise<Source> {
  const trimmedName = source.name.trim();
  const trimmedRootPath = source.root_path.trim();
  if (
    trimmedName.length === 0 ||
    trimmedRootPath.length === 0 ||
    !Number.isInteger(source.priority)
  ) {
    throw new Error("Invalid source input");
  }

  const parsedSource = {
    ...source,
    name: trimmedName,
    root_path: trimmedRootPath,
    scanner_kind: source.scanner_kind ?? "mixed",
    source_origin: source.source_origin ?? "local_folder",
    scan_root: source.scan_root?.trim() ?? "",
  };

  try {
    return await invoke<Source>("create_source", { source: parsedSource });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      ...parsedSource,
      id: parsedSource.id ?? crypto.randomUUID(),
      last_scanned_at: null,
      last_scan_status: "preview",
    };
  }
}

export async function updateSource(source: Source): Promise<Source> {
  try {
    return await invoke<Source>("update_source", { source });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return source;
  }
}

export async function deleteSource(id: string): Promise<void> {
  try {
    await invoke<void>("delete_source", { id });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return;
  }
}

export async function probeSourcePath(
  path: string,
): Promise<SourceProbeResult> {
  try {
    return await invoke<SourceProbeResult>("probe_source_path", { path });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      candidates: [],
      default_source_origin: "local_folder",
      is_container: false,
      root_path: path,
    };
  }
}

export async function splitContainerSource(
  sourceId: string,
): Promise<Source[]> {
  try {
    return await invoke<Source[]>("split_container_source", { sourceId });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function listProfiles(): Promise<TargetProfile[]> {
  try {
    return await invoke<TargetProfile[]>("list_profiles");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackProfiles();
  }
}

export async function createProfile(
  profile: TargetProfileInput,
): Promise<TargetProfile> {
  const id = (profile.id ?? deriveProfileId(profile.name)).trim();
  const name = profile.name.trim();
  const targetPaths = (profile.target_paths ?? [])
    .map((path) => path.trim())
    .filter(Boolean);
  if (id.length === 0 || name.length === 0 || targetPaths.length === 0) {
    throw new Error("Invalid target profile input");
  }
  const parsedProfile = targetProfileFromInput({
    ...profile,
    id,
    name,
    target_paths: targetPaths,
  });

  try {
    return await invoke<TargetProfile>("create_profile", {
      input: parsedProfile,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const profiles = getStoredFallbackProfiles();
    if (profiles.some((candidate) => candidate.id === parsedProfile.id)) {
      throw new Error(`profile already exists: ${parsedProfile.id}`);
    }
    setStoredFallbackProfiles([...profiles, parsedProfile]);
    upsertStoredFallbackAppShortcut(defaultAppShortcut(parsedProfile));
    return parsedProfile;
  }
}

export async function updateProfile(
  profile: TargetProfile,
): Promise<TargetProfile> {
  const id = profile.id.trim();
  const name = profile.name.trim();
  const targetPaths = profile.target_paths
    .map((path) => path.trim())
    .filter(Boolean);
  if (id.length === 0 || name.length === 0 || targetPaths.length === 0) {
    throw new Error("Invalid target profile");
  }
  const parsedProfile: TargetProfile = {
    ...profile,
    id,
    name,
    target_paths: targetPaths,
  };

  try {
    return await invoke<TargetProfile>("update_profile", {
      profile: parsedProfile,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    const profiles = getStoredFallbackProfiles();
    if (!profiles.some((candidate) => candidate.id === parsedProfile.id)) {
      throw new Error(`profile not found: ${parsedProfile.id}`);
    }
    setStoredFallbackProfiles(
      profiles.map((candidate) =>
        candidate.id === parsedProfile.id ? parsedProfile : candidate,
      ),
    );
    upsertStoredFallbackAppShortcut(defaultAppShortcut(parsedProfile));
    return parsedProfile;
  }
}

export async function deleteProfile(id: string): Promise<void> {
  try {
    await invoke<void>("delete_profile", { id });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    if (
      getStoredFallbackMountStatuses().some(
        (status) => status.profile_id === id && status.state === "mounted",
      )
    ) {
      throw new Error(`profile has mounted assets: ${id}`);
    }
    setStoredFallbackProfiles(
      getStoredFallbackProfiles().filter((profile) => profile.id !== id),
    );
    setStoredFallbackAppShortcuts(
      getStoredFallbackAppShortcuts().filter(
        (shortcut) => shortcut.profileId !== id,
      ),
    );
    setStoredFallbackMountStatuses(
      getStoredFallbackMountStatuses().filter(
        (status) => status.profile_id !== id,
      ),
    );
  }
}

export async function getNavigationModel(): Promise<NavigationModel> {
  try {
    return normalizeNavigationModelRoutes(
      mergeNavigationModelDefaults(
        await invoke<NavigationModel>("get_navigation_model"),
        fallbackNavigationModel,
      ),
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackNavigationModel();
  }
}

export async function updateNavigationModel(
  model: NavigationModel,
): Promise<NavigationModel> {
  const normalizedModel = normalizeNavigationModelRoutes(model);
  try {
    return normalizeNavigationModelRoutes(
      await invoke<NavigationModel>("update_navigation_model", {
        model: normalizedModel,
      }),
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    localStorage.setItem(
      FALLBACK_NAVIGATION_STORAGE_KEY,
      JSON.stringify(normalizedModel),
    );
    return normalizedModel;
  }
}

export async function listAppShortcuts(): Promise<AppShortcut[]> {
  try {
    return await invoke<AppShortcut[]>("list_app_shortcuts");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackAppShortcuts().filter(
      (shortcut) => shortcut.enabled,
    );
  }
}

export async function listAppShortcutSettings(): Promise<AppShortcut[]> {
  try {
    return await invoke<AppShortcut[]>("list_app_shortcut_settings");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackAppShortcuts();
  }
}

export async function updateAppShortcuts(
  shortcuts: AppShortcut[],
): Promise<AppShortcut[]> {
  try {
    return await invoke<AppShortcut[]>("update_app_shortcuts", { shortcuts });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    setStoredFallbackAppShortcuts(shortcuts);
    return shortcuts;
  }
}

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

export async function listSkillGroups(): Promise<AssetGroupDetail[]> {
  try {
    return await invoke<AssetGroupDetail[]>("list_skill_groups");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackSkillGroups();
  }
}

export async function createSkillGroup(
  input: AssetGroupInput,
): Promise<AssetGroupDetail> {
  const trimmedName = input.name.trim();
  if (trimmedName.length === 0) {
    throw new Error("Invalid skill group input");
  }
  const parsedInput: AssetGroupInput = {
    ...input,
    name: trimmedName,
  };

  try {
    return await invoke<AssetGroupDetail>("create_skill_group", {
      input: parsedInput,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const now = new Date().toISOString();
    const detail: AssetGroupDetail = {
      group: {
        id: parsedInput.id ?? crypto.randomUUID(),
        name: parsedInput.name,
        description: parsedInput.description ?? null,
        color: parsedInput.color ?? "#10b981",
        asset_kind: "skill",
        display_icon: parsedInput.display_icon ?? null,
        icon_svg: parsedInput.icon_svg ?? null,
        enabled: parsedInput.enabled ?? true,
        sort_order:
          parsedInput.sort_order ?? getStoredFallbackSkillGroups().length * 10,
        rules: parsedInput.rules ?? {
          source_ids: [],
          relative_path_globs: [],
          name_contains: null,
        },
        created_at: now,
        updated_at: now,
      },
      members: [],
      manual_asset_ids: [],
    };
    const groups = [...getStoredFallbackSkillGroups(), detail];
    setStoredFallbackSkillGroups(groups);
    return detail;
  }
}

export async function updateSkillGroup(
  group: AssetGroup,
): Promise<AssetGroupDetail> {
  try {
    return await invoke<AssetGroupDetail>("update_skill_group", { group });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const groups = getStoredFallbackSkillGroups().map((detail) =>
      detail.group.id === group.id
        ? resolveFallbackGroupDetail({ ...detail, group })
        : detail,
    );
    setStoredFallbackSkillGroups(groups);
    return (
      groups.find((detail) => detail.group.id === group.id) ??
      resolveFallbackGroupDetail({ group, members: [], manual_asset_ids: [] })
    );
  }
}

export async function deleteSkillGroup(groupId: string): Promise<void> {
  try {
    await invoke<void>("delete_skill_group", { groupId });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    setStoredFallbackSkillGroups(
      getStoredFallbackSkillGroups().filter(
        (detail) => detail.group.id !== groupId,
      ),
    );
  }
}

export async function setSkillGroupManualMembers(
  groupId: string,
  assetIds: string[],
): Promise<AssetGroupDetail> {
  try {
    return await invoke<AssetGroupDetail>("set_skill_group_manual_members", {
      groupId,
      assetIds,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const groups = getStoredFallbackSkillGroups().map((detail) =>
      detail.group.id === groupId
        ? resolveFallbackGroupDetail({
            ...detail,
            manual_asset_ids: [...new Set(assetIds)],
          })
        : detail,
    );
    setStoredFallbackSkillGroups(groups);
    return (
      groups.find((detail) => detail.group.id === groupId) ??
      getStoredFallbackSkillGroups()[0]!
    );
  }
}

export async function applySkillGroupMount(
  groupId: string,
  profileId: string,
  enabled: boolean,
): Promise<ApplyAssetGroupMountResult> {
  try {
    return await invoke<ApplyAssetGroupMountResult>("apply_skill_group_mount", {
      groupId,
      profileId,
      enabled,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return {
      group_id: groupId,
      profile_id: profileId,
      enabled,
      requested_count: 0,
      updated_count: 0,
      error_count: 0,
      mounts: [],
      statuses: [],
      errors: [],
    };
  }
}

function normalizeExclusiveMountInput(
  input: SkillGroupExclusiveMountInput,
  dryRun: boolean,
): SkillGroupExclusiveMountInput {
  if (
    input.group_ids.length === 0 ||
    !input.group_ids.every((id) => id.trim().length > 0) ||
    input.profile_id.trim().length === 0 ||
    input.mount_selected !== true
  ) {
    throw new Error("Invalid exclusive skill group mount input");
  }
  return {
    ...input,
    group_ids: input.group_ids.map((id) => id.trim()),
    profile_id: input.profile_id.trim(),
    dry_run: dryRun,
  };
}

export async function previewSkillGroupExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): Promise<SkillGroupExclusiveMountPreview> {
  const parsedInput = normalizeExclusiveMountInput(input, true);

  try {
    return await invoke<SkillGroupExclusiveMountPreview>(
      "preview_skill_group_exclusive_mount",
      { input: parsedInput },
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return buildFallbackExclusiveMountPreview(parsedInput);
  }
}

export async function applySkillGroupExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): Promise<ApplySkillGroupExclusiveMountResult> {
  const parsedInput = normalizeExclusiveMountInput(input, false);

  try {
    return await invoke<ApplySkillGroupExclusiveMountResult>(
      "apply_skill_group_exclusive_mount",
      { input: parsedInput },
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return applyFallbackExclusiveMount(parsedInput);
  }
}

export async function scanSources(kind?: AssetKind): Promise<Asset[]> {
  if (isTauriRuntime()) {
    throw new Error("Desktop source scans must use startSourceScan");
  }
  return kind
    ? fallbackAssets.filter((asset) => asset.kind === kind)
    : fallbackAssets;
}

export async function scanSkillSources(): Promise<Asset[]> {
  if (isTauriRuntime()) {
    throw new Error("Desktop source scans must use startSourceScan");
  }
  return fallbackAssets.filter((asset) => asset.kind === "skill");
}

export type SourceScanScope = "all" | "skills";

export async function startSourceScan(
  kind?: AssetKind,
  scope: SourceScanScope = "all",
): Promise<TaskView> {
  return await invoke<TaskView>("start_source_scan", {
    kind: kind ?? null,
    scope,
  });
}

export async function getSourceScanTask(taskId: string): Promise<TaskView> {
  return await invoke<TaskView>("get_source_scan_task", {
    taskId,
  });
}

export async function listSourceScanTasks(): Promise<TaskView[]> {
  return await invoke<TaskView[]>("list_source_scan_tasks");
}

export async function cancelSourceScan(taskId: string): Promise<TaskView> {
  return await invoke<TaskView>("cancel_source_scan", { taskId });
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

const GIT_SOURCE_PULL_TASK_UPDATED_EVENT = "git-source-pull-task-updated";

export async function startGitSourcePull(
  sourceIds: string[],
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("start_git_source_pull", {
    sourceIds,
  });
}

export async function getGitSourcePullTask(
  taskId: string,
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("get_git_source_pull_task", {
    taskId,
  });
}

export async function listGitSourcePullTasks(): Promise<
  GitSourcePullTaskSnapshot[]
> {
  return await invoke<GitSourcePullTaskSnapshot[]>(
    "list_git_source_pull_tasks",
  );
}

export async function cancelGitSourcePull(
  taskId: string,
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("cancel_git_source_pull", {
    taskId,
  });
}

export function subscribeGitSourcePullTasks(
  listener: (snapshot: GitSourcePullTaskSnapshot) => void,
) {
  return listen<GitSourcePullTaskSnapshot>(
    GIT_SOURCE_PULL_TASK_UPDATED_EVENT,
    (event) => {
      listener(event.payload);
    },
  );
}

export async function revealPath(path: string): Promise<void> {
  return await invoke<void>("reveal_path", { path });
}

export async function selectSourceDirectory(
  title: string,
): Promise<string | null> {
  try {
    const selected = await open({
      directory: true,
      multiple: false,
      title,
    });
    return Array.isArray(selected) ? (selected[0] ?? null) : selected;
  } catch {
    return null;
  }
}

export async function selectTargetDirectory(
  title: string,
): Promise<string | null> {
  return selectSourceDirectory(title);
}

export async function selectFilePath(
  title: string,
  extensions?: string[],
): Promise<string | null> {
  try {
    const selected = await open({
      directory: false,
      filters: extensions?.length
        ? [{ extensions, name: extensions.join(", ").toUpperCase() }]
        : undefined,
      multiple: false,
      title,
    });
    return Array.isArray(selected) ? (selected[0] ?? null) : selected;
  } catch {
    return null;
  }
}

const FALLBACK_NAVIGATION_STORAGE_KEY = "assetiweave.preview.navigation";
const FALLBACK_PROFILES_STORAGE_KEY = "assetiweave.preview.profiles";
const FALLBACK_APP_SHORTCUTS_STORAGE_KEY = "assetiweave.preview.appShortcuts";
const FALLBACK_MOUNT_STATUSES_STORAGE_KEY = "assetiweave.preview.mountStatuses";
const FALLBACK_SKILL_GROUPS_STORAGE_KEY = "assetiweave.preview.skillGroups";

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

function parseStoredFallback<T>(
  raw: string,
  guard: (value: unknown) => value is T,
  fallback: T,
): T {
  const parsed: unknown = JSON.parse(raw);
  return guard(parsed) ? parsed : fallback;
}

function isStoredNavigationModel(value: unknown): value is NavigationModel {
  if (!isPlainRecord(value)) {
    return false;
  }
  return (
    typeof value.activeRailId === "string" &&
    typeof value.activeHeaderTabId === "string" &&
    typeof value.activeSubNavId === "string" &&
    Array.isArray(value.railItems) &&
    Array.isArray(value.headerTabs) &&
    isPlainRecord(value.subNavItems)
  );
}

function isStoredTargetProfileList(value: unknown): value is TargetProfile[] {
  return (
    Array.isArray(value) &&
    value.every(
      (item) =>
        isPlainRecord(item) &&
        isNonEmptyString(item.id) &&
        isNonEmptyString(item.name) &&
        isNonEmptyString(item.app_kind) &&
        Array.isArray(item.target_paths) &&
        item.target_paths.length > 0 &&
        item.target_paths.every(isNonEmptyString),
    )
  );
}

function isStoredAppShortcutList(value: unknown): value is AppShortcut[] {
  return (
    Array.isArray(value) &&
    value.every(
      (item) => isPlainRecord(item) && isNonEmptyString(item.profileId),
    )
  );
}

function isStoredSkillGroupDetailList(
  value: unknown,
): value is AssetGroupDetail[] {
  return (
    Array.isArray(value) &&
    value.every(
      (item) =>
        isPlainRecord(item) &&
        isPlainRecord(item.group) &&
        isNonEmptyString(item.group.id) &&
        isNonEmptyString(item.group.name) &&
        Array.isArray(item.members) &&
        Array.isArray(item.manual_asset_ids),
    )
  );
}

function getStoredFallbackNavigationModel(): NavigationModel {
  try {
    const stored = localStorage.getItem(FALLBACK_NAVIGATION_STORAGE_KEY);
    const model = stored
      ? parseStoredFallback(
          stored,
          isStoredNavigationModel,
          fallbackNavigationModel,
        )
      : fallbackNavigationModel;
    return normalizeNavigationModelRoutes(
      mergeNavigationModelDefaults(model, fallbackNavigationModel),
    );
  } catch {
    return normalizeNavigationModelRoutes(fallbackNavigationModel);
  }
}

function mergeNavigationModelDefaults(
  model: NavigationModel,
  defaults: NavigationModel,
): NavigationModel {
  const railItemIds = new Set(model.railItems.map((item) => item.id));
  const headerTabIds = new Set(model.headerTabs.map((item) => item.id));
  const subNavItems = { ...model.subNavItems };

  for (const [parentId, defaultItems] of Object.entries(defaults.subNavItems)) {
    const existingItems = subNavItems[parentId] ?? [];
    const existingIds = new Set(existingItems.map((item) => item.id));
    const existingRouteKeys = new Set(
      existingItems.map((item) => item.routeKey),
    );
    subNavItems[parentId] = [
      ...existingItems,
      ...defaultItems.filter(
        (item) =>
          !existingIds.has(item.id) && !existingRouteKeys.has(item.routeKey),
      ),
    ];
  }

  return {
    ...model,
    headerTabs: [
      ...model.headerTabs,
      ...defaults.headerTabs.filter((item) => !headerTabIds.has(item.id)),
    ],
    railItems: [
      ...model.railItems,
      ...defaults.railItems.filter((item) => !railItemIds.has(item.id)),
    ],
    subNavItems,
  };
}

function getStoredFallbackProfiles(): TargetProfile[] {
  try {
    const stored = localStorage.getItem(FALLBACK_PROFILES_STORAGE_KEY);
    return stored
      ? parseStoredFallback(stored, isStoredTargetProfileList, fallbackProfiles)
      : fallbackProfiles;
  } catch {
    return fallbackProfiles;
  }
}

function setStoredFallbackProfiles(profiles: TargetProfile[]) {
  localStorage.setItem(FALLBACK_PROFILES_STORAGE_KEY, JSON.stringify(profiles));
}

function getStoredFallbackAppShortcuts(): AppShortcut[] {
  const profiles = getStoredFallbackProfiles();
  try {
    const stored = localStorage.getItem(FALLBACK_APP_SHORTCUTS_STORAGE_KEY);
    const shortcuts = stored
      ? parseStoredFallback(
          stored,
          isStoredAppShortcutList,
          fallbackAppShortcuts,
        )
      : fallbackAppShortcuts;
    const shortcutByProfileId = new Map(
      shortcuts.map((shortcut) => [shortcut.profileId, shortcut]),
    );
    return profiles.map((profile) => {
      const shortcut = shortcutByProfileId.get(profile.id);
      return shortcut
        ? {
            ...shortcut,
            appKind: profile.app_kind,
            profileName: profile.name,
          }
        : defaultAppShortcut(profile);
    });
  } catch {
    return profiles.map((profile) => {
      const shortcut = fallbackAppShortcuts.find(
        (candidate) => candidate.profileId === profile.id,
      );
      return shortcut
        ? { ...shortcut, appKind: profile.app_kind, profileName: profile.name }
        : defaultAppShortcut(profile);
    });
  }
}

function setStoredFallbackAppShortcuts(shortcuts: AppShortcut[]) {
  localStorage.setItem(
    FALLBACK_APP_SHORTCUTS_STORAGE_KEY,
    JSON.stringify(shortcuts),
  );
}

function upsertStoredFallbackAppShortcut(shortcut: AppShortcut) {
  setStoredFallbackAppShortcuts([
    ...getStoredFallbackAppShortcuts().filter(
      (candidate) => candidate.profileId !== shortcut.profileId,
    ),
    shortcut,
  ]);
}

function getStoredFallbackSkillGroups(): AssetGroupDetail[] {
  try {
    const stored = localStorage.getItem(FALLBACK_SKILL_GROUPS_STORAGE_KEY);
    const groups = stored
      ? parseStoredFallback(
          stored,
          isStoredSkillGroupDetailList,
          fallbackSkillGroups,
        )
      : fallbackSkillGroups;
    return groups.map(resolveFallbackGroupDetail);
  } catch {
    return fallbackSkillGroups.map(resolveFallbackGroupDetail);
  }
}

function setStoredFallbackSkillGroups(groups: AssetGroupDetail[]) {
  localStorage.setItem(
    FALLBACK_SKILL_GROUPS_STORAGE_KEY,
    JSON.stringify(groups.map(resolveFallbackGroupDetail)),
  );
}

function getStoredFallbackMountStatuses(): AssetMountStatus[] {
  const baseStatuses = fallbackMountStatuses();
  const statusByKey = new Map(
    baseStatuses.map((status) => [
      mountStatusKey(status.asset_id, status.profile_id),
      status,
    ]),
  );

  if (typeof localStorage === "undefined") {
    return baseStatuses;
  }

  try {
    const stored = localStorage.getItem(FALLBACK_MOUNT_STATUSES_STORAGE_KEY);
    const parsed: unknown = stored ? JSON.parse(stored) : [];
    if (Array.isArray(parsed)) {
      for (const candidate of parsed) {
        if (isAssetMountStatus(candidate)) {
          statusByKey.set(
            mountStatusKey(candidate.asset_id, candidate.profile_id),
            candidate,
          );
        }
      }
    }
  } catch {
    return baseStatuses;
  }

  return [...statusByKey.values()];
}

function setStoredFallbackMountStatuses(statuses: AssetMountStatus[]) {
  if (typeof localStorage !== "undefined") {
    localStorage.setItem(
      FALLBACK_MOUNT_STATUSES_STORAGE_KEY,
      JSON.stringify(statuses),
    );
  }
}

function setStoredFallbackMountStatus(
  assetId: string,
  profileId: string,
  enabled: boolean,
): AssetMountUpdateResult {
  const status = fallbackMountStatus(assetId, profileId, enabled);
  const statuses = [
    ...getStoredFallbackMountStatuses().filter(
      (candidate) =>
        candidate.asset_id !== assetId || candidate.profile_id !== profileId,
    ),
    status,
  ];
  setStoredFallbackMountStatuses(statuses);

  const now = new Date().toISOString();
  const profile = getStoredFallbackProfiles().find(
    (candidate) => candidate.id === profileId,
  );
  return {
    mount: {
      asset_id: assetId,
      profile_id: profileId,
      enabled,
      strategy: profile?.deployment_strategy ?? "symlink_to_source",
      created_at: now,
      updated_at: now,
    },
    status,
  };
}

function buildFallbackExclusiveMountPreview(
  input: SkillGroupExclusiveMountInput,
): SkillGroupExclusiveMountPreview {
  const profile = getStoredFallbackProfiles().find(
    (candidate) => candidate.id === input.profile_id,
  );
  if (
    !profile ||
    !profile.enabled ||
    !profile.supported_kinds.includes("skill")
  ) {
    throw new Error(
      `profile does not support skill assets: ${input.profile_id}`,
    );
  }

  const skillAssetById = new Map(
    fallbackAssets
      .filter((asset) => asset.kind === "skill")
      .map((asset) => [asset.id, asset]),
  );
  const selectedSkillIds = new Set<string>();
  const groupIds: string[] = [];
  const seenGroupIds = new Set<string>();
  for (const groupId of input.group_ids) {
    if (seenGroupIds.has(groupId)) {
      continue;
    }
    seenGroupIds.add(groupId);
    const detail = getStoredFallbackSkillGroups().find(
      (group) => group.group.id === groupId,
    );
    if (!detail?.group.enabled) {
      continue;
    }

    groupIds.push(detail.group.id);
    for (const member of detail.members) {
      if (skillAssetById.has(member.asset_id)) {
        selectedSkillIds.add(member.asset_id);
      }
    }
  }

  const statuses = getStoredFallbackMountStatuses();
  const keep: SkillGroupExclusiveMountPreview["keep"] = [];
  const mount: SkillGroupExclusiveMountPreview["mount"] = [];
  const unmount: SkillGroupExclusiveMountPreview["unmount"] = [];

  for (const assetId of selectedSkillIds) {
    const asset = skillAssetById.get(assetId);
    if (!asset) {
      continue;
    }
    const status = statuses.find(
      (candidate) =>
        candidate.asset_id === assetId && candidate.profile_id === profile.id,
    );
    if (status?.state === "mounted") {
      keep.push({ asset_id: asset.id, name: asset.name });
    } else {
      mount.push({ asset_id: asset.id, name: asset.name });
    }
  }

  for (const asset of skillAssetById.values()) {
    if (selectedSkillIds.has(asset.id)) {
      continue;
    }
    const status = statuses.find(
      (candidate) =>
        candidate.asset_id === asset.id && candidate.profile_id === profile.id,
    );
    if (status?.state === "mounted") {
      unmount.push({ asset_id: asset.id, name: asset.name });
    }
  }

  const selected_skill_ids = [...selectedSkillIds].sort();
  keep.sort(compareExclusiveMountItems);
  mount.sort(compareExclusiveMountItems);
  unmount.sort(compareExclusiveMountItems);

  return {
    profile_id: profile.id,
    group_ids: groupIds,
    selected_skill_ids,
    keep,
    mount,
    unmount,
    skipped: [],
    keep_count: keep.length,
    mount_count: mount.length,
    unmount_count: unmount.length,
    skipped_count: 0,
  };
}

function applyFallbackExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): ApplySkillGroupExclusiveMountResult {
  const preview = buildFallbackExclusiveMountPreview(input);
  const affectedAssetIds = new Set([
    ...preview.keep.map((item) => item.asset_id),
    ...preview.mount.map((item) => item.asset_id),
    ...preview.unmount.map((item) => item.asset_id),
  ]);
  const nextStatuses = getStoredFallbackMountStatuses().filter(
    (status) =>
      status.profile_id !== preview.profile_id ||
      !affectedAssetIds.has(status.asset_id),
  );
  const statuses = [
    ...preview.keep.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, true),
    ),
    ...preview.mount.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, true),
    ),
    ...preview.unmount.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, false),
    ),
  ];

  setStoredFallbackMountStatuses([...nextStatuses, ...statuses]);

  return {
    ...preview,
    statuses,
    errors: [],
  };
}

function compareExclusiveMountItems(
  left: SkillGroupExclusiveMountPreview["keep"][number],
  right: SkillGroupExclusiveMountPreview["keep"][number],
) {
  return (
    left.name.localeCompare(right.name) ||
    left.asset_id.localeCompare(right.asset_id)
  );
}

function fallbackMountStatuses(): AssetMountStatus[] {
  return fallbackAssets.flatMap((asset) =>
    getStoredFallbackProfiles().map((profile) =>
      fallbackMountStatus(asset.id, profile.id, false),
    ),
  );
}

function fallbackMountStatus(
  assetId: string,
  profileId: string,
  enabled: boolean,
): AssetMountStatus {
  const asset = fallbackAssets.find((candidate) => candidate.id === assetId);
  const profile = getStoredFallbackProfiles().find(
    (candidate) => candidate.id === profileId,
  );
  const targetDir = profile?.target_paths[0] ?? "";
  return {
    asset_id: assetId,
    profile_id: profileId,
    target_dir: targetDir,
    target_path: [targetDir, asset?.name ?? assetId].filter(Boolean).join("/"),
    state: enabled ? "mounted" : "not_mounted",
    linked_source: enabled ? (asset?.stored_path ?? null) : null,
  };
}

function mountStatusKey(assetId: string, profileId: string) {
  return `${assetId}:${profileId}`;
}

function isAssetMountStatus(candidate: unknown): candidate is AssetMountStatus {
  if (!candidate || typeof candidate !== "object") {
    return false;
  }

  const value = candidate as Partial<AssetMountStatus>;
  return (
    typeof value.asset_id === "string" &&
    typeof value.profile_id === "string" &&
    typeof value.target_dir === "string" &&
    typeof value.target_path === "string" &&
    (value.state === "mounted" ||
      value.state === "not_mounted" ||
      value.state === "conflict" ||
      value.state === "broken")
  );
}

function resolveFallbackGroupDetail(
  detail: AssetGroupDetail,
): AssetGroupDetail {
  const manualIds = new Set(detail.manual_asset_ids);
  const members = new Map<
    AssetGroupDetail["members"][number]["asset_id"],
    AssetGroupDetail["members"][number]["origin"]
  >();
  for (const member of detail.members) {
    if (member.origin === "rule" || member.origin === "manual_and_rule") {
      members.set(
        member.asset_id,
        manualIds.has(member.asset_id) ? "manual_and_rule" : "rule",
      );
    } else if (manualIds.has(member.asset_id)) {
      members.set(member.asset_id, "manual");
    }
  }
  for (const assetId of manualIds) {
    members.set(
      assetId,
      members.get(assetId) === "rule" ? "manual_and_rule" : "manual",
    );
  }

  return {
    ...detail,
    members: [...members].map(([asset_id, origin]) => ({ asset_id, origin })),
    manual_asset_ids: [...manualIds],
  };
}

function fallbackSkillSearch(query: string): SkillSearchResult {
  const normalizedQuery = query.toLowerCase();
  const candidates = [
    {
      acquire_command:
        "aiwc skill acquire --url https://github.com/browser-act/skills --yes",
      clone_url: "https://github.com/browser-act/skills.git",
      default_branch: "main",
      description: "Browser automation and agent workflow skills.",
      match_reason:
        "Repository fallback: preview data for non-Tauri development",
      name: "browser-act/skills",
      stars: 2032,
      url: "https://github.com/browser-act/skills",
    },
    {
      acquire_command:
        "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes",
      clone_url: "https://github.com/util6/util6-agents.git",
      default_branch: "main",
      description:
        "Personal agent skill collection with browser and workflow helpers.",
      match_reason:
        "Resolved concrete Skill directory from skills/browser/SKILL.md",
      name: "util6/util6-agents/skills/browser",
      path: "skills/browser",
      stars: 0,
      url: "https://github.com/util6/util6-agents/tree/main/skills/browser",
    },
  ].filter(
    (candidate) =>
      `${candidate.name} ${candidate.description}`
        .toLowerCase()
        .includes(normalizedQuery) || normalizedQuery.length > 0,
  );

  return {
    candidates,
    provider: "github",
    query,
    warnings: [],
  };
}

function fallbackSkillAcquire(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dry_run: boolean;
}): SkillAcquireResult {
  const pathParts = params.path?.split("/").filter(Boolean) ?? [];
  const urlParts = params.url.split("/").filter(Boolean);
  const inferredName =
    params.name ||
    pathParts[pathParts.length - 1] ||
    urlParts[urlParts.length - 1] ||
    "downloaded-skill";
  return {
    branch: params.branch ?? "main",
    dry_run: params.dry_run,
    name: inferredName,
    path: params.path ?? null,
    provider: "github",
    repo_url: params.url.endsWith(".git")
      ? params.url
      : `${params.url.replace(/\/tree\/.*$/, "")}.git`,
    security_notice:
      "Review the remote Skill contents before importing; AssetIWeave does not execute or trust remote code automatically.",
    skill_path: `~/.assetiweave/skills/staging/${inferredName}`,
    staging_path: `~/.assetiweave/skills/staging/${inferredName}`,
    url: params.url,
    import: params.dry_run
      ? undefined
      : {
          dry_run: false,
          asset: {
            stored_path: `~/.assetiweave/skills/downloaded/${inferredName}`,
            content_hash: null,
            discovered_at: new Date().toISOString(),
            entry_file: "SKILL.md",
            format: "directory",
            id: `fallback-${inferredName}`,
            kind: "skill",
            name: inferredName,
            relative_path: `downloaded/${inferredName}`,
            source_id: "assetiweave-library-skills",
            updated_at: new Date().toISOString(),
          },
        },
  };
}
