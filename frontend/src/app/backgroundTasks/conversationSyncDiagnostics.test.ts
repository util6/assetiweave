import { describe, expect, it } from "vitest";
import {
  conversationSyncNotice,
  readConversationSyncDiagnostics,
} from "./conversationSyncDiagnostics";

describe("readConversationSyncDiagnostics", () => {
  it("reads the four-state outcome and skipped plugins from a sync result", () => {
    const diagnostics = readConversationSyncDiagnostics({
      outcome: "ran",
      skippedPlugins: [
        {
          pluginId: "com.assetiweave.broken-session",
          reason: "plugin_unavailable",
        },
      ],
      results: [{ source_id: "s1" }],
    });

    expect(diagnostics).toEqual({
      outcome: "ran",
      skippedPlugins: [
        {
          pluginId: "com.assetiweave.broken-session",
          reason: "plugin_unavailable",
        },
      ],
    });
  });

  it("drops skipped entries without a plugin id and tolerates a missing array", () => {
    expect(
      readConversationSyncDiagnostics({ outcome: "no_installed_plugins" }),
    ).toEqual({ outcome: "no_installed_plugins", skippedPlugins: [] });
    expect(
      readConversationSyncDiagnostics({
        outcome: "ran",
        skippedPlugins: [{ reason: "plugin_unavailable" }, "garbage"],
      }),
    ).toEqual({ outcome: "ran", skippedPlugins: [] });
  });

  it("returns null when the result has no recognised outcome", () => {
    expect(readConversationSyncDiagnostics(null)).toBeNull();
    expect(readConversationSyncDiagnostics({ results: [] })).toBeNull();
    expect(
      readConversationSyncDiagnostics({ outcome: "something_else" }),
    ).toBeNull();
  });
});

describe("conversationSyncNotice", () => {
  it("guides install when no plugin is installed", () => {
    const notice = conversationSyncNotice({
      outcome: "no_installed_plugins",
      skippedPlugins: [],
    });

    expect(notice).not.toBeNull();
    expect(notice?.isEmptyRun).toBe(true);
    expect(notice?.tone).toBe("warning");
    expect(notice?.titleKey).toBe(
      "settings.conversation.syncEmptyNoInstalledTitle",
    );
    expect(notice?.guideTarget).toBe("scriptMarket");
    expect(notice?.guideLabelKey).toBe(
      "settings.conversation.syncGuideInstall",
    );
  });

  it("guides enablement when plugins exist but none is enabled", () => {
    const notice = conversationSyncNotice({
      outcome: "no_enabled_plugins",
      skippedPlugins: [
        {
          pluginId: "com.assetiweave.codex-session",
          reason: "plugin_disabled",
        },
      ],
    });

    expect(notice?.tone).toBe("warning");
    expect(notice?.titleKey).toBe(
      "settings.conversation.syncEmptyNoEnabledTitle",
    );
    expect(notice?.guideTarget).toBe("scriptMarket");
    expect(notice?.guideLabelKey).toBe("settings.conversation.syncGuideEnable");
    expect(notice?.skippedPlugins).toHaveLength(1);
  });

  it("lists broken plugins and offers repair when every enabled plugin is unavailable", () => {
    const notice = conversationSyncNotice({
      outcome: "enabled_plugins_unavailable",
      skippedPlugins: [
        {
          pluginId: "com.assetiweave.codex-session",
          reason: "plugin_unavailable",
        },
        {
          pluginId: "com.assetiweave.claude-session",
          reason: "plugin_unavailable",
        },
      ],
    });

    expect(notice?.tone).toBe("error");
    expect(notice?.titleKey).toBe(
      "settings.conversation.syncEmptyUnavailableTitle",
    );
    expect(notice?.bodyParams).toEqual({
      count: 2,
      plugins: "com.assetiweave.codex-session, com.assetiweave.claude-session",
    });
    expect(notice?.guideLabelKey).toBe("settings.conversation.syncGuideRepair");
  });

  it("reports skipped plugins for a run that still executed", () => {
    const notice = conversationSyncNotice({
      outcome: "ran",
      skippedPlugins: [
        {
          pluginId: "com.assetiweave.broken-session",
          reason: "plugin_unavailable",
        },
      ],
    });

    expect(notice?.isEmptyRun).toBe(false);
    expect(notice?.tone).toBe("warning");
    expect(notice?.titleKey).toBe("settings.conversation.syncSkippedTitle");
    expect(notice?.summaryParams).toEqual({ count: 1 });
    expect(notice?.skippedPlugins).toHaveLength(1);
  });

  it("stays silent for a clean run with no skips", () => {
    expect(
      conversationSyncNotice({ outcome: "ran", skippedPlugins: [] }),
    ).toBeNull();
  });
});
