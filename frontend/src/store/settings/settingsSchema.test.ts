import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  COLUMN_MIN_WIDTH_MAX,
  COLUMN_MIN_WIDTH_MIN,
  CONTENT_CARD_TOOLBAR_LIMIT_MAX,
  CONTENT_CARD_TOOLBAR_LIMIT_MIN,
  DEFAULT_COLUMN_MIN_WIDTH,
  DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP,
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
  RESULT_PREVIEW_LINE_LIMIT_MAX,
  RESULT_PREVIEW_LINE_LIMIT_MIN,
  createFontFamilySetting,
  defaultSettings,
  fontFamilyCss,
  normalizeStoredSettings,
  resolveFontFamilyCss,
} from "./settingsSchema";

describe("settingsSchema", () => {
  it("enables startup full conversation sync for older stored settings", () => {
    expect(defaultSettings.conversations.autoFullSyncOnStartup).toBe(
      DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP,
    );
    expect(
      normalizeStoredSettings({}).conversations.autoFullSyncOnStartup,
    ).toBe(true);
  });

  it("preserves an explicit startup full conversation sync preference", () => {
    expect(
      normalizeStoredSettings({
        conversations: { autoFullSyncOnStartup: false },
      }).conversations.autoFullSyncOnStartup,
    ).toBe(false);
  });

  it("uses the default column minimum width for older stored settings", () => {
    expect(normalizeStoredSettings({ density: "compact" }).columnMinWidth).toBe(
      DEFAULT_COLUMN_MIN_WIDTH,
    );
  });

  it("preserves a valid stored column minimum width", () => {
    expect(
      normalizeStoredSettings({ columnMinWidth: 360 }).columnMinWidth,
    ).toBe(360);
  });

  it("clamps stored column minimum width to the supported range", () => {
    expect(
      normalizeStoredSettings({ columnMinWidth: 120 }).columnMinWidth,
    ).toBe(COLUMN_MIN_WIDTH_MIN);
    expect(
      normalizeStoredSettings({ columnMinWidth: 900 }).columnMinWidth,
    ).toBe(COLUMN_MIN_WIDTH_MAX);
  });

  it("adds typography and conversation defaults when migrating older settings", () => {
    const settings = normalizeStoredSettings({
      density: "compact",
      theme: "sunlight",
    });

    expect(settings.typography).toEqual(defaultSettings.typography);
    expect(settings.conversations).toEqual(defaultSettings.conversations);
    expect(settings.conversationTranslation).toEqual(
      defaultSettings.conversationTranslation,
    );
    expect(settings.dataBackup).toEqual(defaultSettings.dataBackup);
    expect(settings.conversationRuntimeOverrides).toEqual(
      defaultSettings.conversationRuntimeOverrides,
    );
  });

  it("preserves dynamic and unregistered conversation Card color overrides", () => {
    const settings = normalizeStoredSettings({
      conversations: {
        contentCardColors: {
          "claude-code.reasoning": "#123abc",
          "history.custom-trace": "#fedcba",
          "Invalid Kind": "#ffffff",
        },
      },
    });

    expect(
      settings.conversations.contentCardColors["claude-code.reasoning"],
    ).toBe("#123abc");
    expect(
      settings.conversations.contentCardColors["history.custom-trace"],
    ).toBe("#fedcba");
    expect(
      settings.conversations.contentCardColors["Invalid Kind"],
    ).toBeUndefined();
  });

  it("preserves configured conversation runtime override paths", () => {
    const settings = normalizeStoredSettings({
      conversationRuntimeOverrides: {
        bash: "  /opt/homebrew/bin/bash  ",
        node: "~/.local/bin/node",
        python: "C:\\Python312\\python.exe",
      },
    });

    expect(settings.conversationRuntimeOverrides).toEqual({
      bash: "/opt/homebrew/bin/bash",
      node: "~/.local/bin/node",
      python: "C:\\Python312\\python.exe",
    });
  });

  it("preserves explicit capabilityOverrides when normalizing stored settings", () => {
    const settings = normalizeStoredSettings({
      capabilityOverrides: {
        "session.title": {
          providerInstanceId: "inst-fast",
          modelId: "gpt-4o-mini",
        },
        "context.handoff": {
          providerInstanceId: "inst-deep",
          modelId: null,
        },
        "invalid.entry": { providerInstanceId: "" },
      },
    });

    expect(settings.capabilityOverrides).toEqual({
      "session.title": {
        providerInstanceId: "inst-fast",
        modelId: "gpt-4o-mini",
      },
      "context.handoff": {
        providerInstanceId: "inst-deep",
        modelId: null,
      },
    });
  });

  it("drops invalid conversation runtime override paths", () => {
    const settings = normalizeStoredSettings({
      conversationRuntimeOverrides: {
        bash: "x".repeat(4097),
        node: "node",
        python: "",
      },
    });

    expect(settings.conversationRuntimeOverrides).toEqual(
      defaultSettings.conversationRuntimeOverrides,
    );
  });

  it("preserves a configured database backup directory", () => {
    const settings = normalizeStoredSettings({
      dataBackup: {
        customDirectory: "  /Volumes/Asset Backups  ",
      },
    });

    expect(settings.dataBackup.customDirectory).toBe("/Volumes/Asset Backups");
  });

  it("drops invalid database backup directory values", () => {
    const settings = normalizeStoredSettings({
      dataBackup: {
        customDirectory: "x".repeat(4097),
      },
    });

    expect(settings.dataBackup.customDirectory).toBe("");
  });

  it("preserves custom page-level typography overrides", () => {
    const contentFontFamily = createFontFamilySetting(
      "custom",
      "Inter Variable",
    );
    const codeFontFamily = createFontFamilySetting(
      "custom",
      "Maple Mono NF CN",
    );
    const sessionBrowserFontFamily = createFontFamilySetting(
      "custom",
      "LXGW WenKai",
    );
    const settings = normalizeStoredSettings({
      typography: {
        codeFontFamily,
        contentFontFamily,
        contentFontSize: 16,
        interfaceFontFamily: createFontFamilySetting(
          "custom",
          "SF Pro Display",
        ),
      },
      conversations: {
        contentFontFamily: createFontFamilySetting(
          "custom",
          "Atkinson Hyperlegible",
        ),
        contentFontSize: 15,
        resultPreviewLineLimit: 12,
        sessionBrowserFontFamily,
        sessionBrowserFontSize: 12,
        sessionToolbarCompact: false,
      },
    });

    expect(settings.typography.codeFontFamily).toEqual(codeFontFamily);
    expect(settings.typography.contentFontFamily).toEqual(contentFontFamily);
    expect(settings.typography.contentFontSize).toBe(16);
    expect(settings.typography.interfaceFontFamily).toEqual(
      createFontFamilySetting("custom", "SF Pro Display"),
    );
    expect(settings.conversations.contentFontFamily).toEqual(
      createFontFamilySetting("custom", "Atkinson Hyperlegible"),
    );
    expect(settings.conversations.contentFontSize).toBe(15);
    expect(settings.conversations.resultPreviewLineLimit).toBe(12);
    expect(settings.conversations.sessionBrowserFontFamily).toEqual(
      sessionBrowserFontFamily,
    );
    expect(settings.conversations.sessionBrowserFontSize).toBe(12);
    expect(settings.conversations.sessionToolbarCompact).toBe(false);
    expect(settings.conversationTranslation.targetLanguage).toBe(
      defaultSettings.conversationTranslation.targetLanguage,
    );
  });

  it("migrates and normalizes conversation translation settings", () => {
    expect(
      normalizeStoredSettings({
        conversations: {
          translationTargetLanguage: "  Spanish (Latin America)  ",
        },
      }).conversationTranslation.targetLanguage,
    ).toBe("Spanish (Latin America)");
    const normalized = normalizeStoredSettings({
      conversationTranslation: {
        cli: "gemini",
        model: "gemini-2.5-pro",
        promptTemplate: "Translate into {targetLanguage}: {content}",
        provider: "cli",
        targetLanguage: "French\n\nCanadian",
      },
    });
    expect(normalized.aiBusinessBindings["translation.card"]).toEqual({
      providerInstanceId: "gemini",
      modelId: "gemini-2.5-pro",
    });
    expect(normalized.conversationTranslation).toEqual({
      customInstructions: "Translate into {targetLanguage}: {content}",
      provider: "cli",
      targetLanguage: "French Canadian",
    });
    expect(
      normalizeStoredSettings({
        conversationTranslation: {
          cli: "custom",
          model: "x".repeat(200),
          promptTemplate: "",
          provider: "google",
          targetLanguage: "zh-CN",
        },
      }).conversationTranslation,
    ).toEqual({
      ...defaultSettings.conversationTranslation,
      provider: "cli",
    });
  });

  it("migrates and normalizes prompt optimization settings", () => {
    const legacyDefaultPrompt = [
      "You are an expert prompt editor.",
      "Rewrite the content into a clearer, more actionable prompt.",
      "Keep the user's intent, constraints, domain terms, variables, Markdown, and code fences.",
      "Improve structure, remove ambiguity, and make the requested outcome explicit.",
      "Target working language: {targetLanguage}.",
      "Return only the optimized prompt. Do not add commentary.",
      "",
      "<content>",
      "{content}",
      "</content>",
    ].join("\n");

    const customized = normalizeStoredSettings({
      promptOptimization: {
        promptTemplate:
          "  Optimize this request for a technical audience.\r\n\r\n{content}  ",
      },
    });

    expect(customized.promptOptimization).toEqual({
      customInstructions:
        "Optimize this request for a technical audience.\n\n{content}",
    });
    expect(
      normalizeStoredSettings({
        promptOptimization: { promptTemplate: "" },
      }).promptOptimization,
    ).toEqual(defaultSettings.promptOptimization);
    expect(
      normalizeStoredSettings({
        promptOptimization: { promptTemplate: legacyDefaultPrompt },
      }).promptOptimization,
    ).toEqual({ customInstructions: null });
    expect(
      normalizeStoredSettings({
        promptOptimization: {
          customInstructions: "Be terse.",
          promptTemplate: "Ignored legacy template",
        },
      }).promptOptimization,
    ).toEqual({ customInstructions: "Be terse." });
  });

  it("migrates legacy translation runtime settings into the translation.card slot", () => {
    const settings = normalizeStoredSettings({
      conversationTranslation: {
        cli: "gemini",
        model: "  gemini-2.5-pro  ",
        provider: "cli",
        targetLanguage: "English",
      },
    });

    expect(settings.aiBusinessBindings["translation.card"]).toEqual({
      providerInstanceId: "gemini",
      modelId: "gemini-2.5-pro",
    });
    expect(settings.conversationTranslation).toEqual({
      customInstructions: null,
      provider: "cli",
      targetLanguage: "English",
    });
  });

  it("exposes the five core AI business slots", () => {
    const settings = normalizeStoredSettings({});
    expect(Object.keys(settings.aiBusinessBindings).sort()).toEqual([
      "external.inference",
      "memory.cognition",
      "memory.recall",
      "prompt.optimization",
      "translation.card",
    ]);
    // 退役的伪槽位与四项记忆生成槽位不得再出现在设置里。
    expect(settings).not.toHaveProperty("agentAssignments");
    expect(settings).not.toHaveProperty("agentCapabilityAssignments");
    expect(settings).not.toHaveProperty("agentModels");
    expect(settings).not.toHaveProperty("aiRuntime");
  });

  it("normalizes Memory generation, usage, and exclusion settings", () => {
    expect(normalizeStoredSettings({}).memory).toEqual({
      generationEnabled: true,
      usageEnabled: true,
      recentWindowHours: 48,
      watermarkTime1: "02:00",
      watermarkTime2: "14:00",
      generationSkillAssetId: null,
      excludedSessionIds: [],
      excludedSourceIds: [],
    });
    expect(
      normalizeStoredSettings({
        memory: {
          generationEnabled: false,
          usageEnabled: false,
          recentWindowHours: 72,
          watermarkTime1: "03:00",
          watermarkTime2: "15:00",
          generationSkillAssetId: "custom.skill",
          excludedSessionIds: [" session-1 ", "session-1"],
          excludedSourceIds: ["source-1"],
        },
      }).memory,
    ).toEqual({
      generationEnabled: false,
      usageEnabled: false,
      recentWindowHours: 72,
      watermarkTime1: "03:00",
      watermarkTime2: "15:00",
      generationSkillAssetId: "custom.skill",
      excludedSessionIds: ["session-1"],
      excludedSourceIds: ["source-1"],
    });
  });

  it("normalizes command result preview line limits", () => {
    expect(
      normalizeStoredSettings({
        conversations: { resultPreviewLineLimit: 12 },
      }).conversations.resultPreviewLineLimit,
    ).toBe(12);
    expect(
      normalizeStoredSettings({
        conversations: { resultPreviewLineLimit: 2 },
      }).conversations.resultPreviewLineLimit,
    ).toBe(RESULT_PREVIEW_LINE_LIMIT_MIN);
    expect(
      normalizeStoredSettings({
        conversations: { resultPreviewLineLimit: 2000 },
      }).conversations.resultPreviewLineLimit,
    ).toBe(RESULT_PREVIEW_LINE_LIMIT_MAX);
  });

  it("fills content card preference defaults for legacy stored settings", () => {
    expect(defaultSettings.conversations.contentCardOrder).toEqual([]);
    expect(defaultSettings.conversations.contentCardToolbarLimit).toBe(
      DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
    );
    expect(defaultSettings.conversations.contentCardDefaultVisibility).toEqual(
      {},
    );

    const settings = normalizeStoredSettings({ density: "compact" });
    expect(settings.conversations.contentCardOrder).toEqual([]);
    expect(settings.conversations.contentCardToolbarLimit).toBe(4);
    expect(settings.conversations.contentCardDefaultVisibility).toEqual({});
  });

  it("normalizes content card order keys and dedupes while keeping first occurrence order", () => {
    expect(
      normalizeStoredSettings({
        conversations: {
          contentCardOrder: [
            " command ",
            "file_change",
            "COMMAND",
            "Invalid Key",
            "answer",
            "file-change",
            "claude-code.diff",
          ],
        },
      }).conversations.contentCardOrder,
    ).toEqual(["command", "file-change", "answer", "claude-code.diff"]);

    expect(
      normalizeStoredSettings({
        conversations: { contentCardOrder: "not-an-array" },
      }).conversations.contentCardOrder,
    ).toEqual([]);
  });

  it("clamps and falls back content card toolbar limit values", () => {
    expect(
      normalizeStoredSettings({
        conversations: { contentCardToolbarLimit: 6 },
      }).conversations.contentCardToolbarLimit,
    ).toBe(6);
    expect(
      normalizeStoredSettings({
        conversations: { contentCardToolbarLimit: 0 },
      }).conversations.contentCardToolbarLimit,
    ).toBe(CONTENT_CARD_TOOLBAR_LIMIT_MIN);
    expect(
      normalizeStoredSettings({
        conversations: { contentCardToolbarLimit: 99 },
      }).conversations.contentCardToolbarLimit,
    ).toBe(CONTENT_CARD_TOOLBAR_LIMIT_MAX);
    expect(
      normalizeStoredSettings({
        conversations: { contentCardToolbarLimit: -4 },
      }).conversations.contentCardToolbarLimit,
    ).toBe(CONTENT_CARD_TOOLBAR_LIMIT_MIN);
    expect(
      normalizeStoredSettings({
        conversations: { contentCardToolbarLimit: 4.6 },
      }).conversations.contentCardToolbarLimit,
    ).toBe(5);

    for (const invalid of [NaN, Infinity, -Infinity, "5", null, {}, []]) {
      expect(
        normalizeStoredSettings({
          conversations: { contentCardToolbarLimit: invalid },
        }).conversations.contentCardToolbarLimit,
      ).toBe(DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT);
    }
  });

  it("keeps only valid boolean content card default visibility entries", () => {
    expect(
      normalizeStoredSettings({
        conversations: {
          contentCardDefaultVisibility: {
            answer: false,
            file_change: false,
            command: "hidden",
            "Invalid Key": true,
            "claude-code.diff": true,
            prompt_envelope: false,
          },
        },
      }).conversations.contentCardDefaultVisibility,
    ).toEqual({
      answer: false,
      "file-change": false,
      "claude-code.diff": true,
      "prompt-envelope": false,
    });

    expect(
      normalizeStoredSettings({
        conversations: { contentCardDefaultVisibility: ["invalid"] },
      }).conversations.contentCardDefaultVisibility,
    ).toEqual({});
  });

  it("migrates legacy font tokens to single editable font names", () => {
    const settings = normalizeStoredSettings({
      typography: {
        codeFontFamily: "mono",
        contentFontFamily: "serif",
        interfaceFontFamily: "jetbrains",
      },
      conversations: {
        contentFontFamily: "system",
        sessionBrowserFontFamily: "mono",
      },
    });

    expect(settings.typography.codeFontFamily).toEqual(
      createFontFamilySetting("mono"),
    );
    expect(settings.typography.contentFontFamily).toEqual(
      createFontFamilySetting("serif"),
    );
    expect(settings.typography.interfaceFontFamily).toEqual(
      createFontFamilySetting("jetbrains"),
    );
    expect(settings.conversations.contentFontFamily).toEqual(
      createFontFamilySetting("system"),
    );
    expect(settings.conversations.sessionBrowserFontFamily).toEqual(
      createFontFamilySetting("mono"),
    );
  });

  it("migrates legacy CSS font-family stacks to the primary font name", () => {
    const settings = normalizeStoredSettings({
      typography: {
        codeFontFamily: fontFamilyCss.mono,
        contentFontFamily:
          '"Inter Variable", ui-sans-serif, system-ui, sans-serif',
        interfaceFontFamily: fontFamilyCss.jetbrains,
      },
      conversations: {
        sessionBrowserFontFamily: '"LXGW WenKai", Georgia, serif',
      },
    });

    expect(settings.typography.codeFontFamily).toEqual(
      createFontFamilySetting("mono"),
    );
    expect(settings.typography.contentFontFamily).toEqual(
      createFontFamilySetting("custom", "Inter Variable"),
    );
    expect(settings.typography.interfaceFontFamily).toEqual(
      createFontFamilySetting("jetbrains"),
    );
    expect(settings.conversations.sessionBrowserFontFamily).toEqual(
      createFontFamilySetting("custom", "LXGW WenKai"),
    );
  });

  it("resolves single font names to CSS font-family stacks at render time", () => {
    expect(
      resolveFontFamilyCss(
        createFontFamilySetting("custom", "Maple Mono NF CN"),
        "mono",
      ),
    ).toBe(
      '"Maple Mono NF CN", "JetBrains Mono", "SFMono-Regular", Consolas, monospace',
    );
    expect(
      resolveFontFamilyCss(createFontFamilySetting("jetbrains"), "sans"),
    ).toBe(fontFamilyCss.jetbrains);
  });

  it("preserves custom mode even when the custom font name matches a preset font", () => {
    const settings = normalizeStoredSettings({
      typography: {
        codeFontFamily: createFontFamilySetting("custom", "JetBrains Mono"),
      },
    });

    expect(settings.typography.codeFontFamily).toEqual(
      createFontFamilySetting("custom", "JetBrains Mono"),
    );
  });

  it("normalizes invalid typography values", () => {
    const settings = normalizeStoredSettings({
      typography: {
        baseFontSize: 99,
        codeFontFamily: createFontFamilySetting("custom", "Arial; color: red"),
      },
      conversations: {
        contentFontSize: 2,
        sessionBrowserFontFamily: createFontFamilySetting(
          "custom",
          "Bad { font-family: serif }",
        ),
      },
    });

    expect(settings.typography.baseFontSize).toBe(FONT_SIZE_MAX);
    expect(settings.typography.codeFontFamily).toBe(
      defaultSettings.typography.codeFontFamily,
    );
    expect(settings.conversations.contentFontSize).toBe(FONT_SIZE_MIN);
    expect(settings.conversations.sessionBrowserFontFamily).toBe(
      defaultSettings.typography.contentFontFamily,
    );
  });

  it("normalizes missing or invalid locale to null, and preserves valid locales", () => {
    expect(normalizeStoredSettings({}).locale).toBeNull();
    expect(normalizeStoredSettings({ locale: null }).locale).toBeNull();
    expect(normalizeStoredSettings({ locale: "zh" }).locale).toBe("zh");
    expect(normalizeStoredSettings({ locale: "en" }).locale).toBe("en");
    expect(normalizeStoredSettings({ locale: "fr" }).locale).toBeNull();
    expect(normalizeStoredSettings({ locale: 123 }).locale).toBeNull();
  });

  it("normalizes columnLayouts filtering invalid entries and preserving valid arrays", () => {
    expect(normalizeStoredSettings({}).columnLayouts).toEqual({});
    expect(
      normalizeStoredSettings({ columnLayouts: null }).columnLayouts,
    ).toEqual({});
    expect(
      normalizeStoredSettings({ columnLayouts: "invalid" }).columnLayouts,
    ).toEqual({});

    const validLayout = { catalog: [1, 2, 1], explorer: [2, 3] };
    expect(
      normalizeStoredSettings({ columnLayouts: validLayout }).columnLayouts,
    ).toEqual(validLayout);

    // Filters entries with invalid structure or values
    const mixed = {
      valid: [1, 2],
      tooShort: [1],
      tooLong: Array(17).fill(1),
      containsZero: [0, 1],
      containsNegative: [-1, 2],
      containsNonNumber: ["1", 2],
    };
    expect(
      normalizeStoredSettings({ columnLayouts: mixed }).columnLayouts,
    ).toEqual({ valid: [1, 2] });
  });

  it("preserves every BackendSettings field declared in backend/asset_core/src/runtime/app_settings.rs", () => {
    const appSettingsRsPath = path.resolve(
      import.meta.dirname,
      "../../../../backend/asset_core/src/runtime/app_settings.rs",
    );
    const rustSource = fs.readFileSync(appSettingsRsPath, "utf8");
    const expectedKeys = extractBackendSettingsCamelKeys(rustSource);
    expect(expectedKeys.length).toBeGreaterThanOrEqual(9);
    expect(expectedKeys).toContain("capabilityOverrides");
    expect(expectedKeys).toContain("iconRegistry");

    const populatedFixture: Record<string, unknown> = {
      memory: { generationEnabled: false },
      conversations: { autoFullSyncOnStartup: false },
      conversationTranslation: { targetLanguage: "English" },
      promptOptimization: { customInstructions: "Keep concise." },
      iconRegistry: { source: "https://icons.example.com/registry.json" },
      aiBusinessBindings: {
        "translation.card": { providerInstanceId: "inst-a", modelId: "m1" },
      },
      capabilityOverrides: {
        "session.title": { providerInstanceId: "inst-fast", modelId: null },
      },
      locale: "zh",
      columnLayouts: { catalog: [1, 2] },
    };

    const normalized = normalizeStoredSettings(
      populatedFixture,
    ) as unknown as Record<string, unknown>;
    const dropped = findDroppedBackendSettingsKeys(expectedKeys, normalized);
    expect(
      dropped,
      `normalizeStoredSettings in frontend/src/store/settings/settingsSchema.ts dropped BackendSettings field(s) declared in backend/asset_core/src/runtime/app_settings.rs: ${dropped.join(", ")}`,
    ).toEqual([]);
    expect(normalized.iconRegistry).toEqual({
      source: "https://icons.example.com/registry.json",
    });
  });

  it("failure proof: detects pre-fix missing capabilityOverrides or unmapped future BackendSettings field", () => {
    const simulatedRust = `
pub struct BackendSettings {
    #[serde(default)]
    pub memory: MemorySettings,
    #[serde(default)]
    pub capability_overrides: BTreeMap<String, AiBusinessBindingSetting>,
    #[serde(default)]
    pub future_policy: FuturePolicy,
}
`;
    const expectedKeys = extractBackendSettingsCamelKeys(simulatedRust);
    const dropped = findDroppedBackendSettingsKeys(expectedKeys, {
      memory: {},
    });
    expect(dropped).toEqual(["capabilityOverrides", "futurePolicy"]);
  });
});

function snakeToCamel(input: string): string {
  return input.replace(/_([a-z0-9])/g, (_, ch: string) => ch.toUpperCase());
}

function extractBackendSettingsCamelKeys(rustSource: string): string[] {
  const match = rustSource.match(
    /pub struct BackendSettings\s*\{([\s\S]*?)\n\}/,
  );
  if (!match) {
    throw new Error(
      "failed to locate `pub struct BackendSettings` in backend/asset_core/src/runtime/app_settings.rs",
    );
  }
  const fields: string[] = [];
  for (const fieldMatch of match[1].matchAll(
    /^\s*pub\s+([a-z][a-z0-9_]*)\s*:/gm,
  )) {
    fields.push(snakeToCamel(fieldMatch[1]));
  }
  return fields;
}

function findDroppedBackendSettingsKeys(
  expectedKeys: string[],
  normalized: Record<string, unknown>,
): string[] {
  return expectedKeys.filter(
    (key) => !(key in normalized) || normalized[key] === undefined,
  );
}
