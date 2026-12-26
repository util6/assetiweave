/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../store/brandIcons/brandIconStore";
import type { AppShortcutIconSvg } from "../../types";
import {
  AppShortcutIcon,
  AppShortcutIconForShortcut,
  APP_SHORTCUT_ICON_FRAME_CLASS,
  appShortcutIconFrameStyle,
  resolveAppShortcutAccentColor,
} from "./AppShortcutIcon";

afterEach(() => {
  resetBrandIconRegistryForTests();
});

describe("AppShortcutIcon", () => {
  it("renders a built-in icon from the unified SVG asset catalog", () => {
    const html = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="claude"
        className="icon"
        displayIcon="app:claude"
      />,
    );

    expect(html).toContain('class="icon"');
    expect(html).toContain('viewBox="0 0 24 24"');
    expect(html).toContain("M4.709 15.955");
  });

  it("keeps a saved custom SVG ahead of the built-in app icon", () => {
    const customIcon: AppShortcutIconSvg = {
      paths: [{ d: "M0 0h24v24H0z" }],
      viewBox: "0 0 24 24",
    };
    const html = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="claude"
        displayIcon="app:claude"
        iconSvg={customIcon}
      />,
    );

    expect(html).toContain("M0 0h24v24H0z");
    expect(html).not.toContain("M4.709 15.955");
  });

  it("renders newly added app icons such as kiro and zcode", () => {
    const kiroHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="kiro"
        className="icon"
        displayIcon="app:kiro"
      />,
    );
    expect(kiroHtml).toContain('viewBox="0 0 1024 1024"');
    expect(kiroHtml).toContain("M507.03104 244.768");

    const zcodeHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="zcode"
        className="icon"
        displayIcon="app:zcode"
      />,
    );
    expect(zcodeHtml).toContain('viewBox="0 0 1024 1024"');
    expect(zcodeHtml).toContain("M515.072 154.624L437.76");
  });

  it("resolves custom profiles with matched profileId and legacy single-letter icon", () => {
    const zcodeCustomHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="custom"
        className="icon"
        displayIcon="Z"
        profileId="zcode"
        profileName="Zcode"
      />,
    );
    expect(zcodeCustomHtml).toContain('viewBox="0 0 1024 1024"');
    expect(zcodeCustomHtml).toContain("M515.072 154.624L437.76");

    const kiroCustomHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="custom"
        className="icon"
        displayIcon="K"
        profileId="kiro"
        profileName="Kiro"
      />,
    );
    expect(kiroCustomHtml).toContain('viewBox="0 0 1024 1024"');
    expect(kiroCustomHtml).toContain("M507.03104 244.768");
  });

  it("keeps text fallback for unmatched custom profiles", () => {
    const fallbackHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="custom"
        className="icon"
        displayIcon="+"
        profileId="custom"
        profileName="Custom"
      />,
    );
    expect(fallbackHtml).toContain(
      '<span class="icon" style="border-radius:22%;overflow:hidden">+</span>',
    );
  });

  it("uses a Mac Dock rounded frame for app icon containers", () => {
    expect(APP_SHORTCUT_ICON_FRAME_CLASS).toContain("rounded-[22%]");
    expect(APP_SHORTCUT_ICON_FRAME_CLASS).toContain("overflow-hidden");
    expect(appShortcutIconFrameStyle("#10b981")).toMatchObject({
      borderRadius: "22%",
      overflow: "hidden",
    });
  });

  it("resolves historical adapter aliases such as claude-code and open-code", () => {
    const claudeHtml = renderToStaticMarkup(
      <AppShortcutIcon appKind="claude-code" displayIcon="app:claude-code" />,
    );
    expect(claudeHtml).toContain("M4.709 15.955");

    const openCodeHtml = renderToStaticMarkup(
      <AppShortcutIcon appKind="open_code" displayIcon="app:open_code" />,
    );
    expect(openCodeHtml).toContain("M16 6H8v12h8V6zm4 16H4V2h16v20z");
  });

  it("renders web-only brands from the shared registry", () => {
    const chatgptHtml = renderToStaticMarkup(
      <AppShortcutIcon appKind="chatgpt-web" displayIcon="app:chatgpt-web" />,
    );
    expect(chatgptHtml).toContain("M22.2819 9.8211");

    const qwenHtml = renderToStaticMarkup(
      <AppShortcutIcon appKind="qwen-web" displayIcon="app:qwen-web" />,
    );
    expect(qwenHtml).toContain("M19.713 2.825");
  });

  it("caps unmatched fallback text so full names never render as cutoff fragments", () => {
    const html = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="custom"
        className="icon"
        displayIcon="Claude Code"
        profileId="mystery"
        profileName="Mystery App"
      />,
    );

    expect(html).toContain(">Cl<");
    expect(html).not.toContain("Claude Code");
    expect(html).not.toContain("Clau");
  });

  it("resolves accent colors for legacy aliases and web brands", () => {
    expect(resolveAppShortcutAccentColor("claude-code")).toBe("#d97757");
    expect(resolveAppShortcutAccentColor("open_code")).toBe("#6366f1");
    expect(resolveAppShortcutAccentColor("chatgpt-web")).toBe("#10a37f");
    expect(resolveAppShortcutAccentColor("mystery-app")).toBeUndefined();
  });

  it("prefers Icon Center customized SVG and accent color across AppShortcutIcon, AppShortcutIconForShortcut, and accent helper", () => {
    const customSvg =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18"/></svg>';
    publishBrandIconRegistry([
      {
        brandKey: "claude",
        displayName: "Claude",
        aliases: ["claude-code"],
        accentColor: "#112233",
        legacyIcon: "C",
        svgContent: customSvg,
        source: "user",
        sourceUrl: null,
        contentHash: "hash-custom-claude",
        updatedAt: "2026-12-26T00:00:00Z",
        customized: true,
      },
    ]);

    const directHtml = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="claude"
        className="icon"
        displayIcon="app:claude"
        iconSvg={{ paths: [{ d: "M1 1h2v2H1z" }], viewBox: "0 0 24 24" }}
      />,
    );
    expect(directHtml).toContain("<rect");
    expect(directHtml).not.toContain("M1 1h2v2H1z");
    expect(directHtml).not.toContain("M4.709 15.955");

    const shortcutHtml = renderToStaticMarkup(
      <AppShortcutIconForShortcut
        className="icon"
        shortcut={{
          profileId: "claude-code",
          profileName: "Claude Code",
          appKind: "claude",
          displayIcon: "app:claude",
          accentColor: "#d97757",
          enabled: true,
        }}
      />,
    );
    expect(shortcutHtml).toContain("<rect");
    expect(shortcutHtml).not.toContain("M4.709 15.955");

    expect(resolveAppShortcutAccentColor("claude-code")).toBe("#112233");
  });

  it("renders text fallback when Icon Center explicitly overrides a brand to empty SVG", () => {
    publishBrandIconRegistry([
      {
        brandKey: "codex",
        displayName: "Codex",
        aliases: [],
        accentColor: "#223344",
        legacyIcon: "CX",
        svgContent: "",
        source: "user",
        sourceUrl: null,
        contentHash: "hash-text-codex",
        updatedAt: "2026-12-26T00:00:00Z",
        customized: true,
      },
    ]);

    const html = renderToStaticMarkup(
      <AppShortcutIcon
        appKind="codex"
        className="icon"
        displayIcon="app:codex"
      />,
    );
    expect(html).toContain(">CX<");
  });
});
