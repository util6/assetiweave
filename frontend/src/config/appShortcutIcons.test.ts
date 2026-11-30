/* @vitest-environment jsdom */

import { describe, expect, it } from "vitest";
import { appIdentityCatalog, defaultAppProfileIds } from "./appIdentity";
import {
  appShortcutIconAssetsByKind,
  appShortcutIconCatalog,
  appShortcutIconAccentColors,
  appShortcutIcons,
} from "./appShortcutIcons";

describe("app shortcut icon assets", () => {
  it("derives every renderable brand from the shared registry", () => {
    const registryIds = appIdentityCatalog
      .map((identity) => identity.id)
      .sort();
    const assetKeys = Object.keys(appShortcutIconAssetsByKind).sort();
    const iconKeys = Object.keys(appShortcutIcons).sort();

    expect(iconKeys).toEqual(registryIds);
    expect(assetKeys).toEqual(registryIds);
    expect(iconKeys).toEqual(expect.arrayContaining(["chatgpt", "qwen"]));
    expect(iconKeys).toEqual(
      expect.arrayContaining([
        "antigravity",
        "claude",
        "codebuddy",
        "codex",
        "cursor",
        "gemini",
        "hermes",
        "kiro",
        "openclaw",
        "opencode",
        "qoder",
        "workbuddy",
        "zcode",
      ]),
    );
  });

  it("preserves path data and legacy display icon compatibility", () => {
    for (const [appKind, definition] of Object.entries(appShortcutIcons)) {
      expect(definition.paths.length, appKind).toBeGreaterThan(0);
      expect(definition.viewBox, appKind).toMatch(/^0 0 \d+ \d+$/);
      expect(
        appShortcutIconAssetsByKind[appKind].legacyIcon,
        appKind,
      ).toBeTruthy();
      expect(appShortcutIconAssetsByKind[appKind].svg, appKind).toContain(
        "<svg",
      );
      expect(appShortcutIconAssetsByKind[appKind].accentColor, appKind).toMatch(
        /^#[0-9a-fA-F]{6}$/,
      );
      expect(appShortcutIconAccentColors[appKind], appKind).toBe(
        appShortcutIconAssetsByKind[appKind].accentColor,
      );
    }
  });

  it("only offers default target profile brands in the settings icon picker", () => {
    expect(appShortcutIconCatalog.map((item) => item.appKind)).toEqual(
      defaultAppProfileIds,
    );
    expect(appShortcutIconCatalog).toHaveLength(13);
    expect(appShortcutIconCatalog.map((item) => item.appKind)).not.toContain(
      "chatgpt",
    );
    expect(appShortcutIconCatalog.map((item) => item.appKind)).not.toContain(
      "qwen",
    );
  });
});
