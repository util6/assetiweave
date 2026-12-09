import clsx from "clsx";
import type { CSSProperties } from "react";
import type { AppShortcut } from "../../types";
import {
  findAppShortcut,
  resolveAppAccentColor,
  resolveAppIdentity,
} from "../../config/appIdentity";
import { hasIconSvgGeometry } from "../../config/safeSvgAst";
import { useBrandIconRegistry } from "../../hooks/useBrandIconRegistry";
import {
  AppShortcutIcon,
  APP_SHORTCUT_ICON_FRAME_CLASS,
  appIconFallbackText,
  appShortcutIconFrameStyle,
} from "./AppShortcutIcon";
import { SafeSvgIcon } from "./SafeSvgIcon";

/** 设置页实时预览用覆盖（未落库）。 */
export interface AppBrandBadgeOverride {
  accentColor?: string | null;
  displayIcon?: string | null;
  svgContent?: string | null;
}

export interface AppBrandBadgeProps {
  appKind?: string | null;
  className?: string;
  displayName?: string | null;
  iconClassName?: string;
  override?: AppBrandBadgeOverride | null;
  profileId?: string | null;
  profileName?: string | null;
  shortcut?: AppShortcut | null;
  shortcuts?: readonly AppShortcut[] | null;
  style?: CSSProperties;
  /**
   * `brand`（默认）= 品牌色微光外框；`theme` = 同一份矢量但按主题主色着色。
   */
  tone?: "brand" | "theme";
}

/**
 * 统一品牌徽章（工单 391）。渲染优先级：
 * 1. `override.svgContent`（设置页实时预览）；
 * 2. 过渡期兼容的用户 `AppShortcut` 自定义 SVG；
 * 3. 图标中心（`useBrandIconRegistry`）合并视图的品牌矢量；
 * 4. 静态内置注册表品牌矢量；
 * 5. 安全的 1-2 字符文字占位。
 *
 * 图标中心通过模块级 store 同步读取，因此本组件**无需任何 Provider**，
 * 既有 `renderToStaticMarkup(<AppBrandBadge …/>)` 测试零改造继续通过。
 */
export function AppBrandBadge({
  appKind,
  className,
  displayName,
  iconClassName,
  override,
  profileId,
  profileName,
  shortcut,
  shortcuts,
  style,
  tone = "brand",
}: AppBrandBadgeProps) {
  const registry = useBrandIconRegistry();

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

  const entry =
    registry.resolve(appKind) ??
    registry.resolve(profileId) ??
    registry.resolve(profileName) ??
    registry.resolve(matchedShortcut?.appKind);

  const overrideSvg = override?.svgContent?.trim() || null;
  // 只给文字占位、不给 SVG 时，预览必须退化成文字占位（图标中心的两种自定义形态）。
  const overrideText = overrideSvg
    ? null
    : override?.displayIcon?.trim() || null;
  const registryHasTenantTruth = Boolean(
    entry && (entry.customized || registry.tenantId !== ""),
  );
  const customIcon =
    !registryHasTenantTruth &&
    matchedShortcut?.iconSvg &&
    hasIconSvgGeometry(matchedShortcut.iconSvg)
      ? matchedShortcut.iconSvg
      : null;
  const entrySvg = entry?.svgContent?.trim() || null;

  const accentColor =
    tone === "theme"
      ? null
      : (override?.accentColor ??
        (registryHasTenantTruth
          ? (entry?.accentColor ?? matchedShortcut?.accentColor)
          : (matchedShortcut?.accentColor ?? entry?.accentColor)) ??
        identity?.accentColor ??
        resolveAppAccentColor(appKind ?? profileId ?? profileName));

  const frameStyle = appShortcutIconFrameStyle(accentColor);
  const resolvedStyle = frameStyle ? { ...frameStyle, ...style } : style;
  const iconClass = clsx("size-1/2", iconClassName);

  return (
    <span
      aria-hidden="true"
      className={clsx(
        APP_SHORTCUT_ICON_FRAME_CLASS,
        className ?? "size-8",
        tone === "theme" && "text-primary",
      )}
      style={resolvedStyle}
    >
      {overrideSvg ? (
        <SafeSvgIcon className={iconClass} source={overrideSvg} />
      ) : overrideText ? (
        <span
          className={clsx(
            "inline-flex items-center justify-center text-caption font-bold leading-none",
            iconClassName,
          )}
        >
          {appIconFallbackText(overrideText)}
        </span>
      ) : customIcon ? (
        <AppShortcutIcon
          appKind={matchedShortcut?.appKind ?? "custom"}
          className={iconClass}
          displayIcon=""
          iconSvg={customIcon}
        />
      ) : entrySvg ? (
        <SafeSvgIcon className={iconClass} source={entrySvg} />
      ) : identity ? (
        <AppShortcutIcon
          appKind={identity.id}
          className={iconClass}
          displayIcon={`app:${identity.id}`}
        />
      ) : (
        <span
          className={clsx(
            "inline-flex items-center justify-center text-caption font-bold leading-none",
            iconClassName,
          )}
        >
          {appIconFallbackText(
            override?.displayIcon ??
              entry?.legacyIcon ??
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
