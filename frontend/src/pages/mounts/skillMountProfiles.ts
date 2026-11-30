import {
  defaultAppProfileIds,
  resolveAppDisplayName,
} from "../../config/appIdentity";
import type { AppKind } from "../../types";

const CUSTOM_APP_KIND: AppKind = "custom";

/**
 * Canonical label for an app kind / legacy brand alias. Registry-backed, so
 * `codebuddy`, `code-buddy`, `zcode` and friends render their 规范品牌名.
 */
export function formatAppKindLabel(kind: string): string {
  if (kind === CUSTOM_APP_KIND) {
    return "Custom";
  }
  return resolveAppDisplayName(kind);
}

/**
 * The 13 default target Profile brands derived from the shared registry
 * (`default_profile: true`), in registry order with canonical display names.
 * Web-only brands such as ChatGPT / Qwen (`default_profile: false`) never
 * appear here.
 */
const defaultProfileAppKindOptions: { label: string; value: AppKind }[] =
  defaultAppProfileIds.map((id) => ({
    label: resolveAppDisplayName(id),
    value: id as AppKind,
  }));

/**
 * App Profile dialog choices: the passthrough `custom` kind plus the 13
 * registry default target brands.
 */
export const appProfileKindOptions: { label: string; value: AppKind }[] = [
  { label: formatAppKindLabel(CUSTOM_APP_KIND), value: CUSTOM_APP_KIND },
  ...defaultProfileAppKindOptions,
];
