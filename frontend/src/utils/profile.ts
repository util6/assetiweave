import { resolveAppAccentColor } from "../config/appIdentity";
import type {
  AppKind,
  AppShortcut,
  TargetProfile,
  TargetProfileInput,
  TargetProfileRuleSet,
} from "../types";
import { abbreviateHomePath } from "./path";

export interface AppProfileFormValues {
  accentColor: string;
  appKind: AppKind;
  displayIcon: string;
  enabled: boolean;
  name: string;
  shortcutEnabled: boolean;
  targetPath: string;
}

export function deriveProfileId(name: string) {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

export function hasProfileIdConflict(
  profileId: string,
  profiles: TargetProfile[],
  editingProfileId?: string,
) {
  return profiles.some(
    (profile) => profile.id === profileId && profile.id !== editingProfileId,
  );
}

/**
 * Resolves the machine-readable path to show for a target profile.
 *
 * The backend projects `display_target_paths` from the stored portable anchor
 * (`@config/...`, `~/...`) without persisting it, so it must always win when
 * present. Older backends and fixtures omit it; fall back to home
 * abbreviation of the stored anchor. This lives in `utils/profile.ts` (not
 * `utils/path.ts`) because the precedence rule is part of the TargetProfile
 * contract shared with `buildTargetProfileInput`.
 */
export function displayProfilePath(
  profile: Pick<TargetProfile, "display_target_paths" | "target_paths">,
) {
  const displayPath = profile.display_target_paths?.[0]?.trim();
  if (displayPath) {
    return displayPath;
  }
  return abbreviateHomePath(profile.target_paths[0] ?? "");
}

export function buildTargetProfileInput(
  values: AppProfileFormValues,
  editingProfile?: TargetProfile | null,
): TargetProfileInput {
  const name = values.name.trim();
  const targetPath = values.targetPath.trim();
  const baseProfile = editingProfile ?? null;
  // Compare against what the dialog initially showed, not the stored anchor:
  // the input is seeded with the resolved display path, so an untouched path
  // field must keep the original portable `target_paths` (ADR-0020).
  const initialDisplayPath = baseProfile
    ? displayProfilePath(baseProfile).trim()
    : "";
  const targetPaths =
    baseProfile && targetPath === initialDisplayPath
      ? baseProfile.target_paths
      : [targetPath];

  return {
    app_kind: values.appKind,
    deployment_strategy:
      baseProfile?.deployment_strategy ?? "symlink_to_source",
    enabled: values.enabled,
    exclude: baseProfile?.exclude ?? defaultProfileExclude(),
    id: baseProfile?.id ?? deriveProfileId(name),
    include: baseProfile?.include ?? defaultProfileInclude(),
    name,
    safety: baseProfile?.safety ?? {
      allow_overwrite: false,
      allow_remove: false,
    },
    supported_kinds: baseProfile?.supported_kinds ?? ["skill"],
    target_paths: targetPaths,
  };
}

export function targetProfileFromInput(
  input: TargetProfileInput,
): TargetProfile {
  const name = input.name.trim();
  return {
    app_kind: input.app_kind ?? "custom",
    deployment_strategy: input.deployment_strategy ?? "symlink_to_source",
    enabled: input.enabled ?? true,
    exclude: input.exclude ?? defaultProfileExclude(),
    id: input.id?.trim() || deriveProfileId(name),
    include: input.include ?? defaultProfileInclude(),
    name,
    safety: input.safety ?? { allow_overwrite: false, allow_remove: false },
    supported_kinds: input.supported_kinds ?? ["skill"],
    target_paths: (input.target_paths ?? [])
      .map((path) => path.trim())
      .filter(Boolean),
  };
}

export function defaultAppShortcut(
  profile: TargetProfile,
  overrides: Partial<AppShortcut> = {},
): AppShortcut {
  return {
    accentColor: defaultAccentColor(profile.app_kind),
    appKind: profile.app_kind,
    displayIcon: defaultDisplayIcon(profile),
    enabled: profile.enabled,
    iconSvg: null,
    profileId: profile.id,
    profileName: profile.name,
    ...overrides,
  };
}

export function defaultProfileInclude(): TargetProfileRuleSet {
  return {
    groups: [],
    kinds: ["skill"],
    path_patterns: [],
    sources: [],
    tags: [],
  };
}

export function defaultProfileExclude(): TargetProfileRuleSet {
  return {
    groups: [],
    kinds: ["unclassified"],
    path_patterns: [],
    sources: [],
    tags: [],
  };
}

function defaultDisplayIcon(profile: TargetProfile) {
  return profile.app_kind === "custom"
    ? profile.name.slice(0, 1).toUpperCase() || "A"
    : `app:${profile.app_kind}`;
}

function defaultAccentColor(appKind: AppKind) {
  return resolveAppAccentColor(appKind);
}
