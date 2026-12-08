import appRegistry from "../../../builtin-assets/app-registry.json";
import { hasIconSvgGeometry, parseSafeSvg } from "./safeSvgAst";
import type { AppShortcut, AppShortcutIconSvg } from "../types";

const CUSTOM_ACCENT_COLOR = "#8c909f";

export interface AppIdentity {
  id: string;
  displayName: string;
  aliases: string[];
  accentColor: string;
  legacyIcon: string;
  defaultProfile: boolean;
  defaultShortcutEnabled: boolean;
  svg: string;
  icon: AppShortcutIconSvg & { legacyIcon: string };
}

export interface AppIdentityTarget {
  appKind?: string | null;
  displayName?: string | null;
  profileId?: string | null;
  profileName?: string | null;
}

/**
 * Mirrors the backend `app_registry` normalization: trim, lowercase and treat
 * underscores as hyphens so legacy adapter ids keep resolving to one brand.
 */
function normalizeKey(value: string): string {
  return value.trim().toLowerCase().replace(/_/g, "-");
}

/**
 * 复用安全 SVG AST 解析器（#391）：白名单几何图元全部保留，非 `<path>` 图元
 * 不再被静默丢弃；只有完全解析不出几何内容时才判定为非法注册表条目。
 */
function parseSvgIcon(source: string): AppShortcutIconSvg {
  const icon = parseSafeSvg(source);
  if (!icon) {
    throw new Error("App registry SVG is not valid SVG");
  }
  if (!hasIconSvgGeometry(icon)) {
    throw new Error("App registry SVG must contain at least one shape");
  }
  return icon;
}

const appIdentities: readonly AppIdentity[] = appRegistry.apps.map((app) => ({
  id: app.id,
  displayName: app.display_name,
  aliases: app.aliases,
  accentColor: app.accent_color,
  legacyIcon: app.legacy_icon,
  defaultProfile: app.default_profile,
  defaultShortcutEnabled: app.default_shortcut_enabled,
  svg: app.svg,
  icon: { ...parseSvgIcon(app.svg), legacyIcon: app.legacy_icon },
}));

const identityByKey = new Map<string, AppIdentity>();
for (const identity of appIdentities) {
  identityByKey.set(normalizeKey(identity.id), identity);
  for (const alias of identity.aliases) {
    identityByKey.set(normalizeKey(alias), identity);
  }
}

/** All brand identities in registry order, including web-only brands. */
export const appIdentityCatalog = appIdentities;

/** Default target Profile brand ids (`default_profile: true`) in registry order. */
export const defaultAppProfileIds: readonly string[] = appIdentities
  .filter((identity) => identity.defaultProfile)
  .map((identity) => identity.id);

/** Resolve any brand id or alias to a known identity, otherwise `null`. */
export function resolveAppIdentity(
  value: string | null | undefined,
): AppIdentity | null {
  if (!value) return null;
  return identityByKey.get(normalizeKey(value)) ?? null;
}

/**
 * Resolve a brand identity to its canonical id. Unknown values are returned as
 * their normalized key so callers can still attempt a best-effort lookup.
 */
export function normalizeAppKind(value: string | null | undefined): string {
  if (!value) return "";
  const key = normalizeKey(value);
  return identityByKey.get(key)?.id ?? key;
}

/** Resolve the canonical brand display name, preserving unknown labels. */
export function resolveAppDisplayName(
  value: string | null | undefined,
): string {
  if (!value) return "";
  return resolveAppIdentity(value)?.displayName ?? value.trim();
}

/** Resolve a brand accent color, falling back to the neutral custom color. */
export function resolveAppAccentColor(
  value: string | null | undefined,
): string {
  return resolveAppIdentity(value)?.accentColor ?? CUSTOM_ACCENT_COLOR;
}

/** Whether a brand is a default target Profile (`default_profile: true`). */
export function isDefaultAppBrand(value: string | null | undefined): boolean {
  return resolveAppIdentity(value)?.defaultProfile ?? false;
}

/**
 * Find the user-configured `AppShortcut` that matches a target. Brand aliases
 * are normalized, so `claude-code` and `claude` resolve to the same shortcut.
 */
export function findAppShortcut(
  shortcuts: readonly AppShortcut[] | null | undefined,
  target: AppIdentityTarget | string | null | undefined,
): AppShortcut | undefined {
  if (!shortcuts?.length || !target) return undefined;

  const brandKey =
    typeof target === "string"
      ? normalizeAppKind(stripAppIconPrefix(target))
      : normalizeAppKind(target.appKind);
  const targetValues = appTargetValues(target);

  return shortcuts.find((shortcut) => {
    if (brandKey && shortcut.appKind !== "custom") {
      if (normalizeAppKind(shortcut.appKind) === brandKey) {
        return true;
      }
    }
    return appShortcutValues(shortcut).some((value) =>
      targetValues.includes(value),
    );
  });
}

function appTargetValues(target: AppIdentityTarget | string): string[] {
  if (typeof target === "string") {
    return [normalizeAppKind(stripAppIconPrefix(target))].filter(Boolean);
  }

  return [
    target.appKind,
    target.profileId,
    target.profileName,
    target.displayName,
  ]
    .filter((value): value is string => Boolean(value))
    .map(normalizeAppKind)
    .filter(Boolean);
}

function stripAppIconPrefix(value: string): string {
  return value.startsWith("app:") ? value.slice(4) : value;
}

function appShortcutValues(shortcut: AppShortcut): string[] {
  return [shortcut.appKind, shortcut.profileId, shortcut.profileName]
    .filter((value): value is string => Boolean(value))
    .map(normalizeAppKind)
    .filter(Boolean);
}
