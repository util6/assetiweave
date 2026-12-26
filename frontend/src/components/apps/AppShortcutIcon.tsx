import { findAppShortcut, normalizeAppKind } from "../../config/appIdentity";
import { hasIconSvgGeometry, parseSafeSvg } from "../../config/safeSvgAst";
import {
  appShortcutIconAccentColors,
  appShortcutIcons as APP_ICONS,
} from "../../config/appShortcutIcons";
import { useBrandIconRegistry } from "../../hooks/useBrandIconRegistry";
import {
  getBrandIconRegistrySnapshot,
  resolveBrandIcon,
} from "../../store/brandIcons/brandIconStore";
import type { AppKind, AppShortcut, AppShortcutIconSvg } from "../../types";
import { SafeSvgIcon } from "./SafeSvgIcon";
import { useMemo, type CSSProperties } from "react";

type AppIconKey = string;

const APP_ICON_TOKEN_PREFIX = "app:";
export const APP_SHORTCUT_ICON_FRAME_CLASS =
  "relative grid aspect-square place-items-center overflow-hidden rounded-[22%] border";

export function AppShortcutIcon({
  appKind,
  className,
  displayIcon,
  iconSvg,
  profileId,
  profileName,
  style,
  svgSource,
}: {
  appKind: AppKind | string;
  className?: string;
  displayIcon: string;
  iconSvg?: AppShortcutIconSvg | null;
  profileId?: string;
  profileName?: string;
  style?: CSSProperties;
  /** 消毒后的标准 SVG 字符串（图标中心下发）；优先于历史结构。 */
  svgSource?: string | null;
}) {
  const registry = useBrandIconRegistry();
  const parsedSource = useMemo(() => parseSafeSvg(svgSource), [svgSource]);
  const tokenKey = displayIcon ? parseAppIconToken(displayIcon) : null;
  const entry =
    registry.resolve(tokenKey) ??
    registry.resolve(appKind) ??
    registry.resolve(profileId) ??
    registry.resolve(profileName);
  const displayIconMatchesBrand =
    !displayIcon ||
    Boolean(tokenKey) ||
    Boolean(
      entry &&
        (displayIcon === entry.legacyIcon ||
          normalizeAppKind(displayIcon) === entry.brandKey),
    );
  const registryHasIconTruth = Boolean(
    entry && (entry.customized || registry.loaded) && displayIconMatchesBrand,
  );
  const entryParsedSvg = useMemo(
    () => (entry?.svgContent ? parseSafeSvg(entry.svgContent) : null),
    [entry?.svgContent],
  );

  if (parsedSource) {
    return (
      <SafeSvgIcon
        className={className}
        icon={parsedSource}
        style={{ ...style, borderRadius: "22%", overflow: "hidden" }}
      />
    );
  }

  if (registryHasIconTruth && entry) {
    if (entryParsedSvg) {
      return (
        <SafeSvgIcon
          className={className}
          icon={entryParsedSvg}
          style={{ ...style, borderRadius: "22%", overflow: "hidden" }}
        />
      );
    }
    if (entry.customized) {
      return (
        <span
          className={className}
          style={{ ...style, borderRadius: "22%", overflow: "hidden" }}
        >
          {appIconFallbackText(
            entry.legacyIcon || displayIcon || entry.displayName,
          )}
        </span>
      );
    }
  }

  const icon = hasIconSvgGeometry(iconSvg)
    ? iconSvg
    : (displayIconMatchesBrand ? entryParsedSvg : null) ??
      resolveAppIcon(displayIcon, appKind, profileId, profileName);
  if (!icon) {
    return (
      <span
        className={className}
        style={{ ...style, borderRadius: "22%", overflow: "hidden" }}
      >
        {appIconFallbackText(displayIcon)}
      </span>
    );
  }

  return (
    <SafeSvgIcon
      className={className}
      icon={icon}
      style={{ ...style, borderRadius: "22%", overflow: "hidden" }}
    />
  );
}

export function AppShortcutIconForShortcut({
  className,
  shortcut,
}: {
  className?: string;
  shortcut: AppShortcut;
}) {
  return (
    <AppShortcutIcon
      appKind={shortcut.appKind}
      className={className}
      displayIcon={shortcut.displayIcon}
      iconSvg={shortcut.iconSvg}
      profileId={shortcut.profileId}
      profileName={shortcut.profileName}
    />
  );
}

export function appIconToken(appKindOrKey: AppKind | string) {
  const normalized = normalizeAppKind(appKindOrKey);
  return normalized in APP_ICONS ? `${APP_ICON_TOKEN_PREFIX}${normalized}` : "";
}

export function shortcutUsesAppIcon(shortcut: AppShortcut) {
  return (
    !shortcut.iconSvg &&
    Boolean(
      resolveAppIcon(
        shortcut.displayIcon,
        shortcut.appKind,
        shortcut.profileId,
        shortcut.profileName,
      ),
    )
  );
}

export function shortcutCustomIconText(shortcut: AppShortcut) {
  return shortcutUsesAppIcon(shortcut) ? "" : shortcut.displayIcon;
}

export function supportsAppIcon(appKindOrKey: string): boolean {
  return normalizeAppKind(appKindOrKey) in APP_ICONS;
}

export function resolveAppIconKey(
  target:
    | {
        appKind?: string | null;
        profileId?: string | null;
        profileName?: string | null;
        displayIcon?: string | null;
      }
    | string
    | null
    | undefined,
): string | null {
  if (!target) {
    return null;
  }

  if (typeof target === "string") {
    const token = parseAppIconToken(target);
    if (token) return token;
    const normalized = normalizeAppKind(target);
    if (normalized in APP_ICONS) return normalized;
    return null;
  }

  const { appKind, profileId, profileName, displayIcon } = target;
  if (displayIcon) {
    const token = parseAppIconToken(displayIcon);
    if (token) return token;
  }

  if (appKind) {
    const normalized = normalizeAppKind(appKind);
    if (normalized in APP_ICONS) return normalized;
  }

  if (profileId) {
    const normalized = normalizeAppKind(profileId);
    if (normalized in APP_ICONS) return normalized;
  }

  if (profileName) {
    const normalized = normalizeAppKind(profileName);
    if (normalized in APP_ICONS) return normalized;
  }

  if (displayIcon) {
    for (const [key, asset] of Object.entries(APP_ICONS)) {
      if (displayIcon === asset.legacyIcon) {
        if (
          (profileId && normalizeAppKind(profileId).includes(key)) ||
          (profileName && normalizeAppKind(profileName).includes(key))
        ) {
          return key;
        }
      }
    }
  }

  return null;
}

export function resolveAppShortcutAccentColor(
  target:
    | {
        appKind?: string | null;
        profileId?: string | null;
        profileName?: string | null;
        displayIcon?: string | null;
      }
    | string
    | null
    | undefined,
  shortcuts: AppShortcut[] = [],
) {
  const appKey = resolveAppIconKey(target);
  const configuredShortcut = findAppShortcut(shortcuts, target);
  const snapshot = getBrandIconRegistrySnapshot();
  const entry =
    typeof target === "string"
      ? (resolveBrandIcon(appKey, snapshot) ??
        resolveBrandIcon(target, snapshot))
      : (resolveBrandIcon(appKey, snapshot) ??
        resolveBrandIcon(target?.appKind, snapshot) ??
        resolveBrandIcon(target?.profileId, snapshot) ??
        resolveBrandIcon(target?.profileName, snapshot));

  if (entry?.customized && entry.accentColor) {
    return entry.accentColor;
  }

  return (
    configuredShortcut?.accentColor ??
    (appKey ? appShortcutIconAccentColors[appKey] : undefined)
  );
}

export function appShortcutIconFrameStyle(
  accentColor?: string | null,
): CSSProperties | undefined {
  if (!accentColor) {
    return undefined;
  }

  return {
    backgroundColor: `${accentColor}1f`,
    borderColor: `${accentColor}66`,
    borderRadius: "22%",
    color: accentColor,
    overflow: "hidden",
  };
}

export function resolveAppIcon(
  displayIcon?: string | null,
  appKind?: string | null,
  profileId?: string | null,
  profileName?: string | null,
) {
  if (displayIcon) {
    const tokenIconKey = parseAppIconToken(displayIcon);
    if (tokenIconKey && tokenIconKey in APP_ICONS) {
      return APP_ICONS[tokenIconKey];
    }
  }

  const appKey = resolveAppIconKey({
    appKind,
    profileId,
    profileName,
    displayIcon,
  });
  if (appKey && appKey in APP_ICONS) {
    if (
      !displayIcon ||
      displayIcon === APP_ICONS[appKey]?.legacyIcon ||
      displayIcon === appIconToken(appKey) ||
      displayIcon === appKey
    ) {
      return APP_ICONS[appKey];
    }
  }

  if (
    appKind &&
    supportsAppIcon(appKind) &&
    displayIcon === APP_ICONS[appKind]?.legacyIcon
  ) {
    return APP_ICONS[appKind];
  }

  return null;
}

function parseAppIconToken(displayIcon: string): AppIconKey | null {
  if (!displayIcon.startsWith(APP_ICON_TOKEN_PREFIX)) {
    return null;
  }

  const key = normalizeAppKind(displayIcon.slice(APP_ICON_TOKEN_PREFIX.length));
  return isAppIconKey(key) ? key : null;
}

function isAppIconKey(value: string): value is AppIconKey {
  return value in APP_ICONS;
}

/**
 * Safe text fallback for unknown apps: at most two meaningful characters so a
 * full display name never gets sliced into a cutoff fragment such as "Cla".
 */
export function appIconFallbackText(value: string): string {
  const trimmed = value.trim();
  const text = trimmed.startsWith(APP_ICON_TOKEN_PREFIX)
    ? trimmed.slice(APP_ICON_TOKEN_PREFIX.length)
    : trimmed;
  const characters = Array.from(text.replace(/\s+/g, ""));
  return characters.slice(0, 2).join("") || "?";
}
