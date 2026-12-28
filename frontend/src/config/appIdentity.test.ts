/* @vitest-environment jsdom */

import { describe, expect, it } from "vitest";
import type { AppShortcut } from "../types";
import {
  appIdentityCatalog,
  defaultAppProfileIds,
  findAppShortcut,
  normalizeAppKind,
  resolveAppAccentColor,
  resolveAppDisplayName,
  resolveAppIdentity,
} from "./appIdentity";

describe("appIdentity", () => {
  it("normalizes brand aliases with case, whitespace and underscore tolerance", () => {
    expect(normalizeAppKind("claude-code")).toBe("claude");
    expect(normalizeAppKind("  Claude  ")).toBe("claude");
    expect(normalizeAppKind("CLAUDE-CODE")).toBe("claude");
    expect(normalizeAppKind("open-code")).toBe("opencode");
    expect(normalizeAppKind("open_code")).toBe("opencode");
    expect(normalizeAppKind("gemini-web")).toBe("gemini");
    expect(normalizeAppKind("code_buddy")).toBe("codebuddy");
    expect(normalizeAppKind("work_buddy")).toBe("workbuddy");
    expect(normalizeAppKind("chatgpt-web")).toBe("chatgpt");
    expect(normalizeAppKind("qwen-web")).toBe("qwen");
    expect(normalizeAppKind("doubao-web")).toBe("doubao");
  });

  it("keeps unknown identities as their normalized key instead of dropping them", () => {
    expect(normalizeAppKind("Third_Party Tool")).toBe("third-party tool");
    expect(resolveAppIdentity("third-party tool")).toBeNull();
  });

  it("resolves canonical display names and falls back to the provided label", () => {
    expect(resolveAppDisplayName("claude-code")).toBe("Claude Code");
    expect(resolveAppDisplayName("gemini-web")).toBe("Gemini");
    expect(resolveAppDisplayName("chatgpt-web")).toBe("ChatGPT");
    expect(resolveAppDisplayName("doubao-web")).toBe("Doubao");
    expect(resolveAppDisplayName("ChatGPT Web")).toBe("ChatGPT Web");
    expect(resolveAppDisplayName("Some Custom App")).toBe("Some Custom App");
    expect(resolveAppDisplayName(null)).toBe("");
  });

  it("resolves brand accent colors and uses the neutral fallback for unknown apps", () => {
    expect(resolveAppAccentColor("claude-code")).toBe("#d97757");
    expect(resolveAppAccentColor("chatgpt-web")).toBe("#10a37f");
    expect(resolveAppAccentColor("qwen")).toBe("#615ced");
    expect(resolveAppAccentColor("doubao-web")).toBe("#3370ff");
    expect(resolveAppAccentColor("custom")).toBe("#8c909f");
    expect(resolveAppAccentColor("mystery-app")).toBe("#8c909f");
  });

  it("derives default target profile brands from the registry, excluding web-only brands", () => {
    expect(defaultAppProfileIds).toHaveLength(13);
    expect(defaultAppProfileIds).toEqual(
      expect.arrayContaining([
        "claude",
        "codex",
        "gemini",
        "opencode",
        "cursor",
        "antigravity",
        "openclaw",
        "kiro",
        "zcode",
        "qoder",
        "hermes",
        "codebuddy",
        "workbuddy",
      ]),
    );
    expect(defaultAppProfileIds).not.toContain("chatgpt");
    expect(defaultAppProfileIds).not.toContain("qwen");
    expect(defaultAppProfileIds).not.toContain("doubao");
  });

  it("exposes the full brand catalog including web-only brands", () => {
    const ids = appIdentityCatalog.map((identity) => identity.id);
    expect(ids).toEqual(
      expect.arrayContaining(["chatgpt", "qwen", "doubao", "claude"]),
    );
    expect(appIdentityCatalog.find((i) => i.id === "chatgpt")).toMatchObject({
      displayName: "ChatGPT",
      accentColor: "#10a37f",
      defaultProfile: false,
    });
  });

  it("finds a user shortcut by normalized app kind or profile id", () => {
    const shortcut = makeShortcut({
      appKind: "claude",
      profileId: "claude",
      profileName: "Claude",
      accentColor: "#111111",
    });

    expect(findAppShortcut([shortcut], "claude-code")).toBe(shortcut);
    expect(findAppShortcut([shortcut], { appKind: "claude-code" })).toBe(
      shortcut,
    );
    expect(findAppShortcut([shortcut], { profileId: "claude" })).toBe(shortcut);
    expect(findAppShortcut([shortcut], "mystery-app")).toBeUndefined();
    expect(findAppShortcut([], "claude")).toBeUndefined();
  });
});

function makeShortcut(overrides: Partial<AppShortcut>): AppShortcut {
  return {
    accentColor: "#8c909f",
    appKind: "custom",
    displayIcon: "C",
    enabled: true,
    profileId: "profile",
    profileName: "Profile",
    ...overrides,
  };
}
