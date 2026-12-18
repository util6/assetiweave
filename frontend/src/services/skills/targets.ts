import { invoke } from "@tauri-apps/api/core";
import { fallbackNavigationModel } from "../../mock/catalog";
import { normalizeNavigationModelRoutes } from "../../router/routes";
import type { NavigationModel } from "../../router/types";
import type {
  AppShortcut,
  TargetProfile,
  TargetProfileInput,
} from "../../types";
import {
  defaultAppShortcut,
  deriveProfileId,
  targetProfileFromInput,
} from "../../utils/profile";
import { isTauriRuntime } from "../runtime";
import {
  FALLBACK_NAVIGATION_STORAGE_KEY,
  getStoredFallbackAppShortcuts,
  getStoredFallbackMountStatuses,
  getStoredFallbackProfiles,
  isPlainRecord,
  parseStoredFallback,
  setStoredFallbackAppShortcuts,
  setStoredFallbackMountStatuses,
  setStoredFallbackProfiles,
  upsertStoredFallbackAppShortcut,
} from "./shared";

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
