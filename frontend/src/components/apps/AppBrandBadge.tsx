import clsx from "clsx";
import type { CSSProperties } from "react";
import type { AppShortcut } from "../../types";
import {
  findAppShortcut,
  resolveAppAccentColor,
  resolveAppIdentity,
} from "../../config/appIdentity";
import {
  AppShortcutIcon,
  APP_SHORTCUT_ICON_FRAME_CLASS,
  appIconFallbackText,
  appShortcutIconFrameStyle,
} from "./AppShortcutIcon";

export interface AppBrandBadgeProps {
  appKind?: string | null;
  className?: string;
  displayName?: string | null;
  iconClassName?: string;
  profileId?: string | null;
  profileName?: string | null;
  shortcut?: AppShortcut | null;
  shortcuts?: readonly AppShortcut[] | null;
  style?: CSSProperties;
}

/**
 * Unified app brand badge. Rendering priority:
 * 1. user `AppShortcut` custom SVG or custom accent color;
 * 2. explicit `appKind` or alias resolved to a registry brand (brand SVG + brand color);
 * 3. a safe 1-2 character placeholder for unknown sources.
 *
 * The full display name is never forwarded as icon text, so long names can no
 * longer be sliced into cutoff fragments such as "Cla".
 */
export function AppBrandBadge({
  appKind,
  className,
  displayName,
  iconClassName,
  profileId,
  profileName,
  shortcut,
  shortcuts,
  style,
}: AppBrandBadgeProps) {
  const matchedShortcut =
    shortcut ??
    findAppShortcut(shortcuts, {
      appKind,
      displayName,
      profileId,
      profileName,
    });

  const identity =
    resolveAppIdentity(appKind) ??
    resolveAppIdentity(profileId) ??
    resolveAppIdentity(profileName) ??
    resolveAppIdentity(matchedShortcut?.appKind);

  const customIcon =
    matchedShortcut?.iconSvg && matchedShortcut.iconSvg.paths.length > 0
      ? matchedShortcut.iconSvg
      : null;

  const accentColor =
    matchedShortcut?.accentColor ??
    identity?.accentColor ??
    resolveAppAccentColor(appKind ?? profileId ?? profileName);

  const frameStyle = appShortcutIconFrameStyle(accentColor);
  const resolvedStyle = frameStyle ? { ...frameStyle, ...style } : style;

  return (
    <span
      aria-hidden="true"
      className={clsx(APP_SHORTCUT_ICON_FRAME_CLASS, className ?? "size-8")}
      style={resolvedStyle}
    >
      {customIcon ? (
        <AppShortcutIcon
          appKind={matchedShortcut?.appKind ?? "custom"}
          className={clsx("size-1/2", iconClassName)}
          displayIcon=""
          iconSvg={customIcon}
        />
      ) : identity ? (
        <AppShortcutIcon
          appKind={identity.id}
          className={clsx("size-1/2", iconClassName)}
          displayIcon={`app:${identity.id}`}
        />
      ) : (
        <span
          className={clsx("text-caption font-bold leading-none", iconClassName)}
        >
          {appIconFallbackText(
            displayName ??
              matchedShortcut?.profileName ??
              profileName ??
              matchedShortcut?.displayIcon ??
              appKind ??
              profileId ??
              "?",
          )}
        </span>
      )}
    </span>
  );
}
