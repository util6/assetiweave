/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { Translator } from "../../../i18n/I18nProvider";
import type { AppShortcut, AppShortcutIconSvg } from "../../../types";
import type { RecentTreeNodeView } from "../../../types/memory";
import { MemoryNodeCard } from "./MemoryNodeCard";

const t: Translator = (key) => key;

const customIcon: AppShortcutIconSvg = {
  paths: [{ d: "M0 0h24v24H0z" }],
  viewBox: "0 0 24 24",
};

function makeNode(sourceAgent: string | null): RecentTreeNodeView {
  return {
    id: "sess1234#T4",
    label: "未探索分支",
    parentId: null,
    recordedAt: "2026-11-13T09:30:00Z",
    sessionAvailable: true,
    sessionTitle: "Rewrite frontend around .state",
    sourceAgent,
    sourceSessionId: "session-uuid-1234",
    status: "unexplored",
    summary: "Add Date Rail timeline switch",
    turnIndex: 4,
  };
}

function renderCard(
  sourceAgent: string | null,
  appShortcuts: AppShortcut[] = [],
): string {
  return renderToStaticMarkup(
    <MemoryNodeCard
      appShortcuts={appShortcuts}
      node={makeNode(sourceAgent)}
      t={t}
    />,
  );
}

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

describe("MemoryNodeCard brand rendering", () => {
  it("renders canonical names for legacy brand aliases", () => {
    expect(renderCard("claude-code")).toContain('aria-label="Claude Code"');
    expect(renderCard("open-code")).toContain('aria-label="OpenCode"');
    expect(renderCard("gemini-web")).toContain('aria-label="Gemini"');
  });

  it("prefers a user AppShortcut custom SVG and accent color over the brand icon", () => {
    const html = renderCard("claude-code", [
      makeShortcut({ accentColor: "#123456", iconSvg: customIcon }),
    ]);

    expect(html).toContain("M0 0h24v24H0z");
    expect(html).not.toContain("M4.709 15.955");
    expect(html).toContain("color:#123456");
  });
});
