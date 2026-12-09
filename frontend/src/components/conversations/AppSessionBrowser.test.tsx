/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSessionListItem } from "../../types";
import {
  AppSessionBrowser,
  findConversationAppShortcut,
  type ConversationAppSessionGroup,
} from "./AppSessionBrowser";

const t = ((key: string) => key) as unknown as Translator;

function makeSession(adapterId: string): ConversationSessionListItem {
  return {
    id: `${adapterId}-session`,
    source_id: `${adapterId}-source`,
    adapter_id: adapterId,
    external_id: `${adapterId}-external`,
    title: `${adapterId} session`,
    missing: false,
    created_at: "2026-11-30T10:00:00Z",
    imported_at: "2026-11-30T10:00:00Z",
    turn_count: 1,
  };
}

function makeWebGroup(id: string, name: string): ConversationAppSessionGroup {
  const session = makeSession(id);
  return {
    // Web records currently surface as `custom` appKind with a `<brand>-web` id.
    app: { appKind: "custom", id, name },
    projectGroups: [
      { key: id, projectPath: null, sessions: [session], turnCount: 1 },
    ],
    sessions: [session],
    turnCount: 1,
  };
}

function renderBrowser(): string {
  return renderToStaticMarkup(
    <AppSessionBrowser
      appShortcuts={[]}
      columnMinWidth={300}
      groups={[
        makeWebGroup("chatgpt-web", "ChatGPT Web"),
        makeWebGroup("gemini-web", "Gemini Web"),
        makeWebGroup("qwen-web", "Qwen Web"),
      ]}
      onAppSelect={vi.fn()}
      onProjectSelect={vi.fn()}
      onSessionOpen={vi.fn()}
      recordKind="web"
      selectedAppId="chatgpt-web"
      selectedProjectKey={null}
      t={t}
    />,
  );
}

describe("AppSessionBrowser web app group icons", () => {
  it("renders each web brand SVG and brand color from the registry", () => {
    const html = renderBrowser();

    expect(html).toContain("M22.2819 9.8211");
    expect(html).toContain("color:#10a37f");
    expect(html).toContain("M20.616 10.835");
    expect(html).toContain("color:#8e75b2");
    expect(html).toContain("M19.713 2.825");
    expect(html).toContain("color:#615ced");
  });

  it("keeps the more specific web app display names", () => {
    const html = renderBrowser();

    expect(html).toContain("ChatGPT Web");
    expect(html).toContain("Gemini Web");
    expect(html).toContain("Qwen Web");
  });

  it("no longer falls back to the generic window placeholder", () => {
    const html = renderBrowser();

    expect(html).not.toContain(
      "grid size-9 shrink-0 place-items-center rounded-xl",
    );
  });

  it("matches app shortcuts across brand aliases and profileId variations", () => {
    const claudeShortcut = {
      profileId: "claude",
      profileName: "Claude Code",
      appKind: "claude" as const,
      displayIcon: "app:claude",
      accentColor: "#da7756",
      enabled: true,
    };
    const qwenShortcut = {
      profileId: "qwen",
      profileName: "Qwen",
      appKind: "custom" as const,
      displayIcon: "app:qwen",
      accentColor: "#615ced",
      enabled: true,
    };

    expect(
      findConversationAppShortcut([claudeShortcut], {
        appKind: "claude-code",
        id: "claude_code",
        name: "Claude Code",
      }),
    ).toEqual(claudeShortcut);

    expect(
      findConversationAppShortcut([qwenShortcut], {
        appKind: "custom",
        id: "qwen-web",
        name: "Qwen Web",
      }),
    ).toEqual(qwenShortcut);
  });
});
