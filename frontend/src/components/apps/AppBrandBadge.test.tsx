/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { AppShortcut, AppShortcutIconSvg } from "../../types";
import { AppBrandBadge } from "./AppBrandBadge";

const customIcon: AppShortcutIconSvg = {
  paths: [{ d: "M0 0h24v24H0z" }],
  viewBox: "0 0 24 24",
};

describe("AppBrandBadge", () => {
  it("renders the registry brand SVG and brand color for aliases and web brands", () => {
    const chatgptHtml = renderToStaticMarkup(
      <AppBrandBadge
        appKind="chatgpt-web"
        className="size-10"
        displayName="ChatGPT Web"
      />,
    );
    expect(chatgptHtml).toContain("M22.2819 9.8211");
    expect(chatgptHtml).toContain("color:#10a37f");
    expect(chatgptHtml).toContain("rounded-[22%]");

    const claudeHtml = renderToStaticMarkup(
      <AppBrandBadge appKind="claude-code" displayName="Claude Code" />,
    );
    expect(claudeHtml).toContain("M4.709 15.955");
    expect(claudeHtml).toContain("color:#d97757");
  });

  it("lets a user custom SVG override the built-in brand icon", () => {
    const shortcut = makeShortcut({
      accentColor: "#123456",
      iconSvg: customIcon,
    });

    const html = renderToStaticMarkup(
      <AppBrandBadge
        appKind="claude-code"
        displayName="Claude Code"
        shortcut={shortcut}
      />,
    );

    expect(html).toContain("M0 0h24v24H0z");
    expect(html).not.toContain("M4.709 15.955");
    expect(html).toContain("color:#123456");
  });

  it("keeps the built-in icon but honors a user accent color", () => {
    const shortcut = makeShortcut({ accentColor: "#123456" });

    const html = renderToStaticMarkup(
      <AppBrandBadge appKind="claude" shortcut={shortcut} />,
    );

    expect(html).toContain("M4.709 15.955");
    expect(html).toContain("color:#123456");
  });

  it("matches a user shortcut from a list through brand aliases", () => {
    const shortcut = makeShortcut({ accentColor: "#abcdef" });

    const html = renderToStaticMarkup(
      <AppBrandBadge appKind="claude-code" shortcuts={[shortcut]} />,
    );

    expect(html).toContain("color:#abcdef");
  });

  it("renders a safe 1-2 character placeholder for unknown apps", () => {
    const html = renderToStaticMarkup(
      <AppBrandBadge
        appKind="mystery-app"
        className="size-10"
        displayName="Mystery Application"
      />,
    );

    expect(html).toContain(">My<");
    expect(html).not.toContain("Mystery Application");
    expect(html).not.toContain("Myster");
    expect(html).toContain("color:#8c909f");
  });
});

function makeShortcut(overrides: Partial<AppShortcut>): AppShortcut {
  return {
    accentColor: "#8c909f",
    appKind: "claude",
    displayIcon: "app:claude",
    enabled: true,
    profileId: "claude",
    profileName: "Claude",
    ...overrides,
  };
}
