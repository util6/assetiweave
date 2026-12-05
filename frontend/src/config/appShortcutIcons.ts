import { appIdentityCatalog, type AppIdentity } from "./appIdentity";
import type { AppShortcutIconSvg } from "../types";

export interface AppShortcutIconAsset {
  legacyIcon: string;
  accentColor: string;
  svg: string;
}

export interface AppShortcutIconDefinition extends AppShortcutIconSvg {
  legacyIcon?: string;
}

export interface AppShortcutIconCatalogItem {
  appKind: string;
  asset: AppShortcutIconAsset;
  definition: AppShortcutIconDefinition;
}

// The shared brand registry is the only built-in icon source. Every brand can be
// rendered, including web-only brands such as ChatGPT and Qwen.
function toCatalogItem(identity: AppIdentity): AppShortcutIconCatalogItem {
  return {
    appKind: identity.id,
    asset: {
      legacyIcon: identity.legacyIcon,
      accentColor: identity.accentColor,
      svg: identity.svg,
    },
    definition: identity.icon,
  };
}

const allAppShortcutIcons = appIdentityCatalog.map(toCatalogItem);

// The settings icon picker only offers brands that are valid mount profiles so
// that web-only brands never leak into target-profile configuration.
export const appShortcutIconCatalog = allAppShortcutIcons.filter(
  ({ appKind }) =>
    appIdentityCatalog.some(
      (identity) => identity.id === appKind && identity.defaultProfile,
    ),
);

export const appShortcutIconAssetsByKind = Object.fromEntries(
  allAppShortcutIcons.map(({ appKind, asset }) => [appKind, asset]),
) as Record<string, AppShortcutIconAsset>;

export const appShortcutIconAccentColors = Object.fromEntries(
  allAppShortcutIcons.map(({ appKind, asset }) => [appKind, asset.accentColor]),
) as Record<string, string>;

export const appShortcutIcons = Object.fromEntries(
  allAppShortcutIcons.map(({ appKind, definition }) => [appKind, definition]),
) as Record<string, AppShortcutIconDefinition>;
