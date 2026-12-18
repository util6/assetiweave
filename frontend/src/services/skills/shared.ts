import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  fallbackAppShortcuts,
  fallbackAssets,
  fallbackProfiles,
  fallbackSkillGroups,
} from "../../mock/catalog";
import type {
  AppShortcut,
  AssetGroupDetail,
  AssetMountStatus,
  AssetMountUpdateResult,
  TargetProfile,
} from "../../types";
import { defaultAppShortcut } from "../../utils/profile";

export const FALLBACK_NAVIGATION_STORAGE_KEY = "assetiweave.preview.navigation";
export const FALLBACK_PROFILES_STORAGE_KEY = "assetiweave.preview.profiles";
export const FALLBACK_APP_SHORTCUTS_STORAGE_KEY =
  "assetiweave.preview.appShortcuts";
export const FALLBACK_MOUNT_STATUSES_STORAGE_KEY =
  "assetiweave.preview.mountStatuses";
export const FALLBACK_SKILL_GROUPS_STORAGE_KEY =
  "assetiweave.preview.skillGroups";

export function isPlainRecord(
  value: unknown,
): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isNonEmptyString(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

export function parseStoredFallback<T>(
  raw: string,
  guard: (value: unknown) => value is T,
  fallback: T,
): T {
  const parsed: unknown = JSON.parse(raw);
  return guard(parsed) ? parsed : fallback;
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

export function getStoredFallbackProfiles(): TargetProfile[] {
  try {
    const stored = localStorage.getItem(FALLBACK_PROFILES_STORAGE_KEY);
    return stored
      ? parseStoredFallback(stored, isStoredTargetProfileList, fallbackProfiles)
      : fallbackProfiles;
  } catch {
    return fallbackProfiles;
  }
}

export function setStoredFallbackProfiles(profiles: TargetProfile[]) {
  localStorage.setItem(FALLBACK_PROFILES_STORAGE_KEY, JSON.stringify(profiles));
}

export function getStoredFallbackAppShortcuts(): AppShortcut[] {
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

export function setStoredFallbackAppShortcuts(shortcuts: AppShortcut[]) {
  localStorage.setItem(
    FALLBACK_APP_SHORTCUTS_STORAGE_KEY,
    JSON.stringify(shortcuts),
  );
}

export function upsertStoredFallbackAppShortcut(shortcut: AppShortcut) {
  setStoredFallbackAppShortcuts([
    ...getStoredFallbackAppShortcuts().filter(
      (candidate) => candidate.profileId !== shortcut.profileId,
    ),
    shortcut,
  ]);
}

export function getStoredFallbackSkillGroups(): AssetGroupDetail[] {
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

export function setStoredFallbackSkillGroups(groups: AssetGroupDetail[]) {
  localStorage.setItem(
    FALLBACK_SKILL_GROUPS_STORAGE_KEY,
    JSON.stringify(groups.map(resolveFallbackGroupDetail)),
  );
}

export function getStoredFallbackMountStatuses(): AssetMountStatus[] {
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

export function setStoredFallbackMountStatuses(statuses: AssetMountStatus[]) {
  if (typeof localStorage !== "undefined") {
    localStorage.setItem(
      FALLBACK_MOUNT_STATUSES_STORAGE_KEY,
      JSON.stringify(statuses),
    );
  }
}

export function setStoredFallbackMountStatus(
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

export function fallbackMountStatus(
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

export function resolveFallbackGroupDetail(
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

function fallbackMountStatuses(): AssetMountStatus[] {
  return fallbackAssets.flatMap((asset) =>
    getStoredFallbackProfiles().map((profile) =>
      fallbackMountStatus(asset.id, profile.id, false),
    ),
  );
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
