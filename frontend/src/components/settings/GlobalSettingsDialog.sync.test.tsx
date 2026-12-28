// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { NotificationBanner } from "../notifications/NotificationBanner";
import { defaultAppProfileIds } from "../../config/appIdentity";
import { fallbackAppShortcuts } from "../../mock/catalog";
import { navigationModel } from "../../router/menu";
import * as usageService from "../../services/usage";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { GlobalSettingsDialog } from "./GlobalSettingsDialog";

const startSyncMock = vi.hoisted(() => vi.fn());
const resetSettingsMock = vi.hoisted(() => vi.fn());
const updateSettingMock = vi.hoisted(() => vi.fn());
const conversationSyncState = vi.hoisted(() => ({
  tasks: [] as Array<Record<string, unknown>>,
}));

vi.mock("../../app/backgroundTasks/ConversationSyncProvider", () => ({
  useConversationSync: () => ({
    startSync: startSyncMock,
    task: null,
    taskFor: () => null,
    tasks: conversationSyncState.tasks,
  }),
}));

vi.mock("../../app/backgroundTasks/MemoryTaskProvider", () => ({
  useMemoryTasks: () => ({
    cancelTask: vi.fn(),
    refresh: vi.fn().mockResolvedValue(undefined),
    retryTask: vi.fn(),
    task: null,
    tasks: [],
    publicTasks: [],
  }),
}));

vi.mock("../../i18n/I18nProvider", () => ({
  useI18n: () => ({
    locale: "en",
    setLocale: vi.fn(),
    t: (key: string) => key,
  }),
}));

vi.mock("../../store/settings/useAppSettings", async (importOriginal) => {
  const actual =
    await importOriginal<
      typeof import("../../store/settings/useAppSettings")
    >();
  return {
    ...actual,
    useAppSettings: () => ({
      resetSettings: resetSettingsMock,
      retrySave: vi.fn(),
      setColumnLayout: vi.fn(),
      setColumnLayoutAsync: vi.fn().mockResolvedValue(undefined),
      settings: defaultSettings,
      settingsError: null,
      settingsLoaded: true,
      storageInfo: {
        configDir: "/tmp/config",
        configPath: "/tmp/config/settings.json",
        conversationAdapterDir: "/tmp/adapters",
        defaultDataBackupDir: "/tmp/backups",
      },
      updateSetting: updateSettingMock,
    }),
  };
});

vi.mock("../../services/catalog", () => ({
  getSkillBackupSettings: vi.fn().mockResolvedValue({
    default_root_path: "~/.assetiweave/skills",
    display_default_root_path: "~/.assetiweave/skills",
    display_root_path: "~/.assetiweave/skills",
    exists: true,
    expanded_root_path: "~/.assetiweave/skills",
    is_default_root: true,
    root_path: "~/.assetiweave/skills",
  }),
  revealPath: vi.fn(),
  selectTargetDirectory: vi.fn(),
  updateSkillBackupSettings: vi.fn(),
}));

vi.mock("../../services/cliTools", () => ({
  getCliToolsStatus: vi.fn().mockResolvedValue(null),
  installCliTools: vi.fn(),
}));

vi.mock("../../services/conversations", () => ({
  listConversationAdapterRuntimeStatuses: vi.fn().mockResolvedValue([]),
}));

vi.mock("../../services/cardTranslation", () => ({
  checkConversationTranslationAvailability: vi.fn().mockResolvedValue({
    available: true,
    agent_id: "opencode",
    installed: true,
    error: null,
    version: "opencode 1.0.0",
  }),
  listConversationTranslationModels: vi.fn().mockResolvedValue([]),
}));

vi.mock("../../services/aiBindings", () => ({
  listAiBusinessBindings: vi.fn().mockResolvedValue({
    slots: [
      {
        slot: "translation.card",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: "opencode",
        modelId: null,
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [
          {
            instanceId: "opencode",
            displayName: "OpenCode",
            enabled: true,
            available: true,
            probeState: "confirmed",
            selectable: true,
            missingCapabilities: [],
            unconfirmed: false,
            models: [],
            defaultModel: null,
          },
        ],
      },
      {
        slot: "prompt.optimization",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: "opencode",
        modelId: null,
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [],
      },
      {
        slot: "memory.cognition",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: "gone",
        modelId: null,
        repairReason: "instance_missing",
        missingCapabilities: [],
        message: "绑定的运行时实例已不存在（已卸载或已改名），请重新指定",
        candidates: [],
      },
      {
        slot: "memory.recall",
        workloadClass: "stateful_tool_session",
        requiredCapabilities: ["agent_session", "native_resume", "mcp_tools"],
        providerInstanceId: "opencode",
        modelId: null,
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [],
      },
      {
        slot: "external.inference",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: null,
        modelId: null,
        repairReason: "unbound",
        missingCapabilities: [],
        message: "尚未绑定运行时实例",
        candidates: [],
      },
    ],
  }),
}));

function renderSettingsWithBanner(
  props: ComponentProps<typeof GlobalSettingsDialog>,
) {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: Infinity,
      },
    },
  });
  queryClient.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: defaultSettings,
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <GlobalSettingsDialog {...props} />
      <NotificationBanner />
    </QueryClientProvider>,
  );
}

describe("GlobalSettingsDialog", () => {
  beforeEach(() => {
    useNotificationStore.getState().clear();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    conversationSyncState.tasks = [];
    resetSettingsMock.mockReset();
    updateSettingMock.mockReset();
    startSyncMock.mockReset().mockResolvedValue({
      id: "sync-full",
      status: "running",
      source_id: null,
      adapter_id: null,
      record_kind: null,
      mode: "full",
      dry_run: false,
      started_at: "2026-07-27T00:00:00Z",
      finished_at: null,
      result: null,
      error: null,
    });
  });

  afterEach(() => {
    cleanup();
    useNotificationStore.getState().clear();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("exposes clean AI Providers jump entries and normalizes legacy agent panels", () => {
    const onOpenAiProviders = vi.fn();
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="agents.market"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        onOpenAiProviders={onOpenAiProviders}
        open
      />,
    );

    expect(
      screen.getByRole("button", { name: "settings.section.acpRuntime" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "settings.section.acpMarket" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: "settings.section.acpSettings" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: "settings.agents.addCustom" }),
    ).toBeNull();

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.agents.openRuntimeWorkspace",
      }),
    );
    expect(onOpenAiProviders).toHaveBeenCalledWith("acp", "installed");

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.agents.openRuntimeMarket",
      }),
    );
    expect(onOpenAiProviders).toHaveBeenCalledWith("acp", "all");
  });

  it("renders every built-in APP icon as an editable row in the shared APP settings list", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={fallbackAppShortcuts}
        initialPanel="workspace.shortcuts"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(defaultAppProfileIds).toHaveLength(13);
    expect(screen.getAllByLabelText("settings.shortcuts.color")).toHaveLength(
      defaultAppProfileIds.length,
    );
    expect(
      screen.queryByRole("list", { name: "settings.shortcuts.appIcon" }),
    ).toBeNull();
    for (const shortcut of fallbackAppShortcuts) {
      expect(screen.getByText(shortcut.profileName)).toBeTruthy();
      expect(screen.queryByText(shortcut.appKind)).toBeNull();
    }
  });

  it("keeps the Memory panel focused on Memory controls", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.memory"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(
      screen.getByRole("heading", { name: "settings.section.memory" }),
    ).toBeTruthy();
    expect(
      screen.queryByText("settings.conversation.translationCli"),
    ).toBeNull();
    expect(
      screen.queryByText("settings.conversation.translationModel"),
    ).toBeNull();
    expect(
      screen.queryByText("settings.conversation.translationConnection"),
    ).toBeNull();
    expect(screen.queryByText("settings.ai.executionBoundary")).toBeNull();
    expect(screen.getByText("settings.memory.generation")).toBeTruthy();
    expect(screen.getByText("settings.memory.recall")).toBeTruthy();
  });

  it("replaces the Agent picker with a read-only binding summary and deep link", async () => {
    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.memory",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    // 旧的分散代理选择弹窗已彻底移除。
    expect(
      screen.queryByRole("heading", {
        name: "settings.agentCapabilities.dialogTitle",
      }),
    ).toBeNull();

    // 绑定失效必须显式呈现「绑定需修复」与后端给出的原因，而不是静默换一个实例。
    await waitFor(() =>
      expect(screen.getAllByText(/绑定需修复/).length).toBeGreaterThan(0),
    );
    expect(
      screen.getAllByText(/绑定的运行时实例已不存在/).length,
    ).toBeGreaterThan(0);
    // 摘要卡片是只读的：面板本身不得写绑定。
    expect(updateSettingMock).not.toHaveBeenCalledWith(
      "aiBusinessBindings",
      expect.anything(),
    );
  });

  it("deep-links from a settings panel to the AI capabilities routing view", async () => {
    const onOpenAiCapabilities = vi.fn();
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.memory"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        onOpenAiCapabilities={onOpenAiCapabilities}
        open
      />,
    );

    await waitFor(() =>
      expect(
        screen.getAllByRole("button", { name: /前往 AI 业务绑定/ }).length,
      ).toBeGreaterThan(0),
    );
    fireEvent.click(
      screen.getAllByRole("button", { name: /前往 AI 业务绑定/ })[0],
    );

    expect(onOpenAiCapabilities).toHaveBeenCalledWith(
      "bindings",
      "memory.cognition",
    );
  });

  it("keeps settings navigation and modal content in independent scroll containers", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.memory"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    const navigation = screen.getByRole("navigation", {
      name: "settings.navAria",
    });
    expect(navigation.className).toContain("overflow-y-auto");
    expect(navigation.className).toContain("min-h-0");

    // 旧的代理选择弹窗已移除：设置面板里不再有第二个可滚动模态层。
    expect(
      screen.queryByRole("list", {
        name: "settings.agentCapabilities.dialogTitle",
      }),
    ).toBeNull();
  });

  it("does not add a feature-level document scroll lock", () => {
    const previousDocumentOverflow = document.documentElement.style.overflow;
    const previousBodyOverflow = document.body.style.overflow;
    document.documentElement.style.overflow = "scroll";
    document.body.style.overflow = "auto";

    const { unmount } = render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.appearance"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    try {
      expect(document.documentElement.style.overflow).toBe("scroll");
      expect(document.body.style.overflow).toBe("auto");
      expect(document.body.dataset.scrollLocked).toBe("1");
    } finally {
      unmount();
      document.documentElement.style.overflow = previousDocumentOverflow;
      document.body.style.overflow = previousBodyOverflow;
    }
  });

  it("requires explicit confirmation before restoring default settings", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.appearance"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "settings.reset" }));

    expect(resetSettingsMock).not.toHaveBeenCalled();
    const resetConfirmTitle = screen.getByRole("heading", {
      name: "settings.resetConfirmTitle",
    });
    expect(resetConfirmTitle).toBeTruthy();
    expect(
      resetConfirmTitle.closest('[role="dialog"]')?.parentElement?.className,
    ).toContain("z-[60]");

    fireEvent.click(
      screen.getByRole("button", { name: "settings.resetConfirmAction" }),
    );

    expect(resetSettingsMock).toHaveBeenCalledTimes(1);
    expect(
      screen.queryByRole("heading", { name: "settings.resetConfirmTitle" }),
    ).toBeNull();
  });

  it.each([
    ["conversations.translation", "translation.card"],
    ["general.promptOptimization", "prompt.optimization"],
  ] as const)(
    "deep-links the %s panel to its own AI business slot",
    async (initialPanel, slotId) => {
      const onOpenAiCapabilities = vi.fn();
      render(
        <GlobalSettingsDialog
          appShortcuts={[]}
          initialPanel={initialPanel}
          navigationModel={navigationModel}
          onAppShortcutsChange={vi.fn()}
          onClose={vi.fn()}
          onNavigationModelChange={vi.fn()}
          onOpenAiCapabilities={onOpenAiCapabilities}
          open
        />,
      );

      await waitFor(() =>
        expect(
          screen.getAllByRole("button", { name: /前往 AI 业务绑定/ }).length,
        ).toBeGreaterThan(0),
      );
      fireEvent.click(
        screen.getAllByRole("button", { name: /前往 AI 业务绑定/ })[0],
      );

      expect(onOpenAiCapabilities).toHaveBeenCalledWith("bindings", slotId);
    },
  );

  it("shows and stores the editable prompt optimization system prompt", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.promptOptimization"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    const systemPrompt = screen.getByRole("textbox", {
      name: "settings.promptOptimization.systemPrompt",
    });
    expect((systemPrompt as HTMLTextAreaElement).value).toBe(
      defaultSettings.promptOptimization.customInstructions ?? "",
    );

    fireEvent.change(systemPrompt, {
      target: {
        value: "Optimize the request for an implementation plan.",
      },
    });

    expect(updateSettingMock).toHaveBeenCalledWith("promptOptimization", {
      customInstructions: "Optimize the request for an implementation plan.",
    });
  });

  it("starts an all-record full reparse only after explicit confirmation", async () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.fullSyncAction",
      }),
    );
    expect(startSyncMock).not.toHaveBeenCalled();
    const fullSyncConfirmTitle = screen.getByRole("heading", {
      name: "settings.conversation.fullSyncConfirmTitle",
    });
    expect(
      fullSyncConfirmTitle.closest('[role="dialog"]')?.parentElement?.className,
    ).toContain("z-[60]");

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.fullSyncConfirmAction",
      }),
    );

    await waitFor(() =>
      expect(startSyncMock).toHaveBeenCalledWith({
        dry_run: false,
        mode: "full",
        record_kind: null,
      }),
    );
  });

  it("shows source-level progress for a running full reparse", () => {
    conversationSyncState.tasks = [
      {
        id: "sync-full",
        status: "running",
        source_id: null,
        adapter_id: null,
        record_kind: null,
        mode: "full",
        dry_run: false,
        started_at: "2026-07-28T00:00:00Z",
        finished_at: null,
        result: null,
        error: null,
        progress: {
          phase: "syncing",
          completed_source_count: 1,
          total_source_count: 3,
          current_source_name: "Gemini Web",
        },
      },
    ];

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    const progress = screen.getByRole("progressbar", {
      name: "settings.conversation.fullSyncProgressLabel",
    });
    expect(progress.getAttribute("aria-valuenow")).toBe("1");
    expect(progress.getAttribute("aria-valuemax")).toBe("3");
    expect(screen.getByText("Gemini Web")).toBeTruthy();
    const runningButton = screen.getByRole("button", {
      name: "settings.conversation.fullSyncButtonRunningWithProgress",
    });
    expect(runningButton.className).toContain("disabled:opacity-100");
    expect(runningButton.querySelector("svg")?.getAttribute("class")).toContain(
      "motion-safe:animate-spin",
    );
  });

  it("replaces the generic completed status with the empty-run reason and re-enables sync", () => {
    conversationSyncState.tasks = [
      {
        id: "sync-full",
        status: "completed",
        source_id: null,
        adapter_id: null,
        record_kind: null,
        mode: "full",
        dry_run: false,
        started_at: "2026-07-28T00:00:00Z",
        finished_at: "2026-07-28T00:00:04Z",
        result: { outcome: "no_enabled_plugins", skippedPlugins: [] },
        error: null,
      },
    ];

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(
      screen.getByText("settings.conversation.syncEmptyNoEnabledTitle"),
    ).toBeTruthy();
    expect(
      screen.queryByText("settings.conversation.fullSyncCompleted"),
    ).toBeNull();
    const retryButton = screen.getByRole("button", {
      name: "settings.conversation.fullSyncAction",
    }) as HTMLButtonElement;
    expect(retryButton.disabled).toBe(false);
  });

  it("summarises skipped plugins when a completed run still executed", () => {
    conversationSyncState.tasks = [
      {
        id: "sync-full",
        status: "completed",
        source_id: null,
        adapter_id: null,
        record_kind: null,
        mode: "full",
        dry_run: false,
        started_at: "2026-07-28T00:00:00Z",
        finished_at: "2026-07-28T00:00:04Z",
        result: {
          outcome: "ran",
          skippedPlugins: [
            {
              pluginId: "com.assetiweave.broken-session",
              reason: "plugin_unavailable",
            },
          ],
        },
        error: null,
      },
    ];

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(
      screen.getByText("settings.conversation.syncSkippedTitle"),
    ).toBeTruthy();
  });

  it("updates the startup full sync preference from the conversation settings", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    fireEvent.click(
      screen.getByRole("switch", {
        name: "settings.conversation.autoFullSyncOnStartup",
      }),
    );

    expect(updateSettingMock).toHaveBeenCalledWith("conversations", {
      ...defaultSettings.conversations,
      autoFullSyncOnStartup: false,
    });
  });

  it("updates the content card toolbar limit from the unified content card panel", () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.sessions"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(
      screen.getByText("settings.conversation.contentCardSettingsTitle"),
    ).toBeTruthy();
    fireEvent.change(
      screen.getByRole("slider", {
        name: "settings.conversation.contentCardToolbarLimit",
      }),
      { target: { value: "2" } },
    );

    expect(updateSettingMock).toHaveBeenCalledWith("conversations", {
      ...defaultSettings.conversations,
      contentCardToolbarLimit: 2,
    });

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.contentCardRestoreDefaultOrder",
      }),
    );
    expect(updateSettingMock).toHaveBeenLastCalledWith("conversations", {
      ...defaultSettings.conversations,
      contentCardOrder: [],
    });
  });

  it("opens the Skill backup library above the settings surface", async () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.storage"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "backup.action.changeDirectory" }),
    );

    const backupDialogTitle = await screen.findByRole("heading", {
      name: "backup.dialog.title",
    });
    expect(
      backupDialogTitle.closest('[role="dialog"]')?.parentElement?.className,
    ).toContain("z-[60]");
  });

  it("renders manual recent memory generation row and triggers rebuild", async () => {
    const rebuildMemoryScopeMock = vi.fn().mockResolvedValue({
      accepted: true,
      scheduledTaskIds: ["memory-v2-recent-test-1"],
      targetWatermark: null,
      reused: false,
    });
    const memoryService = await import("../../services/memory");
    vi.spyOn(memoryService, "rebuildMemoryScope").mockImplementation(
      rebuildMemoryScopeMock,
    );

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.memory"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(
      screen.getByText("settings.memory.manualGenerateTitle"),
    ).toBeTruthy();
    expect(
      screen.getByText("settings.memory.manualGenerateDescription"),
    ).toBeTruthy();
    const generateBtn = screen.getByRole("button", {
      name: "settings.memory.generateRecentNow",
    });
    expect(generateBtn).toBeTruthy();

    fireEvent.click(generateBtn);

    await waitFor(() => {
      expect(rebuildMemoryScopeMock).toHaveBeenCalledWith(undefined, {
        target: "recent",
      });
    });
  });

  it("shows ~-abbreviated install_dir in CliToolsInstallRow tooltip on overflow", async () => {
    const cliToolsService = await import("../../services/cliTools");
    vi.mocked(cliToolsService.getCliToolsStatus).mockResolvedValueOnce({
      bundled: true,
      installed: true,
      path_configured: true,
      update_available: false,
      install_dir: "/Users/demo/.local/bin",
      path_entry: "/Users/demo/.local/bin",
      shim_path: "/Users/demo/.local/bin/aiwc",
      bundled_cli_path:
        "/Applications/AssetIWeave.app/Contents/Resources/bundled-cli/cli/aiwc",
      installed_version: "0.7.0",
      bundled_version: "0.7.0",
      shadowed_by: null,
      managed_by: "desktop",
      message: "CLI tools installed",
    });

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="general.storage"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    const installDirEl = await screen.findByText("~/.local/bin");
    expect(installDirEl.getAttribute("title")).toBeNull();
    Object.defineProperty(installDirEl, "clientWidth", {
      configurable: true,
      get: () => 60,
    });
    Object.defineProperty(installDirEl, "scrollWidth", {
      configurable: true,
      get: () => 180,
    });
    Object.defineProperty(installDirEl, "clientHeight", {
      configurable: true,
      get: () => 18,
    });
    Object.defineProperty(installDirEl, "scrollHeight", {
      configurable: true,
      get: () => 18,
    });

    fireEvent.mouseEnter(installDirEl);
    await waitFor(() =>
      expect(screen.getByRole("tooltip").textContent).toBe("~/.local/bin"),
    );
    fireEvent.mouseLeave(installDirEl);
  });

  it("exposes standalone models group with 3 subpages and normalizes legacy conversations.pricing", async () => {
    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.pricing"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={vi.fn()}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    expect(screen.getByText("settings.group.models")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "settings.section.modelBindings" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "settings.section.modelPricing" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "settings.section.modelTags" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", {
        name: "settings.section.conversationPricing",
      }),
    ).toBeNull();

    // Legacy conversations.pricing normalizes to models.pricing
    expect(await screen.findByText("参考汇率与在线同步")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "settings.section.modelBindings" }),
    );
    expect(await screen.findByText("原始模型与底座匹配")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "settings.section.modelTags" }),
    );
    expect(await screen.findByText("模型标签管理")).toBeTruthy();
  });

  it("opens the script market from conversations.adapters and closes settings", async () => {
    const { useAppUiStore } = await import("../../store/ui/appUiStore");
    useAppUiStore.getState().closeScriptMarket();
    const onClose = vi.fn();

    render(
      <GlobalSettingsDialog
        appShortcuts={[]}
        initialPanel="conversations.adapters"
        navigationModel={navigationModel}
        onAppShortcutsChange={vi.fn()}
        onClose={onClose}
        onNavigationModelChange={vi.fn()}
        open
      />,
    );

    const openMarketBtn = await screen.findByRole("button", {
      name: "settings.conversation.openPluginMarket",
    });
    fireEvent.click(openMarketBtn);

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(useAppUiStore.getState().scriptMarketRecordKind).toBe("session");
  });

  it("shows unmatched model count badge on models.bindings nav item, hides when 0, and renders zero top banners", async () => {
    let unmatched = true;
    vi.spyOn(usageService, "getModelPricingStatus").mockImplementation(
      async () => ({
        localModelsCount: 0,
        rawModelsCount: 2,
        baseModelsCount: 1,
        exchangeRate: 7.25,
        activeChannel: "litellm",
        catalogVersion: "v1",
        lastUpdatedAt: "2026-12-08T00:00:00Z",
      }),
    );
    vi.spyOn(usageService, "getModelPricingCatalog").mockImplementation(
      async () => ({
        catalogVersion: "v1",
        updatedAt: "2026-12-08T00:00:00Z",
        usdToCnyRate: 7.25,
        activeChannel: "litellm",
        localModels: [],
        modelTags: [],
        rawModels: [
          {
            provider: "custom",
            rawModel: "raw-unmatched-1",
            matchedModelId: unmatched ? null : "gpt-4o",
            matchSource: unmatched ? "unmatched" : "manual_rebind",
            isIgnored: false,
            isManualRebind: !unmatched,
          },
          {
            provider: "openai",
            rawModel: "gpt-4o",
            matchedModelId: "gpt-4o",
            matchSource: "auto_matched",
            isIgnored: false,
            isManualRebind: false,
          },
        ],
        baseModels: [
          {
            baseModelId: "gpt-4o",
            provider: "openai",
            rawModels: ["gpt-4o"],
            currency: "CNY",
            inputPerMillion: 18,
            cacheReadPerMillion: 9,
            cacheWritePerMillion: 18,
            outputPerMillion: 72,
            reasoningPerMillion: 0,
            hasCustomPrice: false,
            hasApiPrice: true,
            tagIds: [],
          },
        ],
      }),
    );
    vi.spyOn(usageService, "setModelPricingIgnored").mockImplementation(
      async () => {
        unmatched = false;
        return {
          localModelsCount: 0,
          rawModelsCount: 2,
          baseModelsCount: 1,
          exchangeRate: 7.25,
          activeChannel: "litellm",
          catalogVersion: "v1",
          lastUpdatedAt: "2026-12-08T00:00:00Z",
        };
      },
    );

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.appearance",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    const bindingsNavBtn = screen.getByRole("button", {
      name: "settings.section.modelBindings",
    });
    expect(await within(bindingsNavBtn).findByText("1")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "settings.section.modelPricing" }),
    );
    expect(await screen.findByText("规范底座价格台账")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "前往模型匹配" })).toBeNull();
    expect(screen.queryByText(/尚未匹配到底座/)).toBeNull();

    fireEvent.click(bindingsNavBtn);
    const unmatchedRow = (await screen.findByText("raw-unmatched-1")).closest(
      "tr",
    ) as HTMLTableRowElement;
    fireEvent.click(within(unmatchedRow).getByRole("button", { name: "忽略" }));

    await waitFor(() =>
      expect(within(bindingsNavBtn).queryByText("1")).toBeNull(),
    );
    expect(within(bindingsNavBtn).queryByText("0")).toBeNull();
  });

  it("broadcasts memory maintenance success and error states without inline alerts or text-status-add", async () => {
    const memoryService = await import("../../services/memory");
    const dupSpy = vi
      .spyOn(memoryService, "duplicateMemoryGenerationSkill")
      .mockResolvedValueOnce({
        id: "skill-dup-1",
        name: "Custom Memory Skill",
        stored_path: "/tmp/memory-skill",
      } as never)
      .mockRejectedValueOnce(new Error("duplicate memory skill failed"));
    const rebuildSpy = vi
      .spyOn(memoryService, "rebuildMemoryScope")
      .mockResolvedValueOnce({
        accepted: true,
        scheduledTaskIds: ["task-1"],
        targetWatermark: null,
        reused: false,
      })
      .mockRejectedValueOnce(new Error("rebuild memory failed"));

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.memory",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    const dialog = screen.getByRole("dialog");

    fireEvent.click(
      screen.getByRole("button", { name: "settings.memory.duplicateSkill" }),
    );
    await waitFor(() => expect(dupSpy).toHaveBeenCalledTimes(1));
    const region = await screen.findByRole("region", {
      name: "notification.aria",
      hidden: true,
    });
    expect(region.textContent).toContain("settings.memory.skillDuplicated");
    expect(dialog.querySelector(".text-status-add")).toBeNull();

    useNotificationStore.getState().clear();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.memory.duplicateSkill" }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" &&
              n.message?.includes("duplicate memory skill failed"),
          ),
      ).toBe(true),
    );
    expect(within(dialog).queryByRole("alert")).toBeNull();

    useNotificationStore.getState().clear();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.memory.generateRecentNow" }),
    );
    await waitFor(() => {
      expect(rebuildSpy).toHaveBeenCalledTimes(1);
      const generateButton = screen.getByRole("button", {
        name: "settings.memory.generateRecentNow",
      }) as HTMLButtonElement;
      expect(generateButton.disabled).toBe(false);
    });
    expect(useNotificationStore.getState().notifications).toEqual([]);
    expect(dialog.querySelector(".text-status-add")).toBeNull();

    useNotificationStore.getState().clear();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.memory.generateRecentNow" }),
    );
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" &&
              n.message?.includes("rebuild memory failed"),
          ),
      ).toBe(true),
    );
    expect(within(dialog).queryByRole("alert")).toBeNull();
  });

  it("broadcasts Skill backup settings load and save errors to NotificationBanner without inline error boxes", async () => {
    const catalogService = await import("../../services/catalog");
    vi.mocked(catalogService.getSkillBackupSettings).mockRejectedValueOnce(
      new Error("load backup failed"),
    );

    const { unmount } = renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.storage",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    const region = await screen.findByRole("region", {
      name: "notification.aria",
      hidden: true,
    });
    expect(region.textContent).toContain("load backup failed");
    expect(screen.queryByText("load backup failed")).toBeTruthy();
    expect(
      within(screen.getByRole("dialog")).queryByText("load backup failed"),
    ).toBeNull();

    unmount();
    useNotificationStore.getState().clear();

    vi.mocked(catalogService.updateSkillBackupSettings).mockRejectedValueOnce(
      new Error("save backup dir failed"),
    );

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.storage",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    fireEvent.click(
      screen.getByRole("button", { name: "backup.action.changeDirectory" }),
    );
    const dialogs = await screen.findAllByRole("dialog");
    const backupDialog = dialogs[dialogs.length - 1];
    const saveBtn = within(backupDialog).getByRole("button", {
      name: "backup.action.save",
    });
    await waitFor(() =>
      expect((saveBtn as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(saveBtn);

    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" &&
              n.message?.includes("save backup dir failed"),
          ),
      ).toBe(true),
    );
    expect(within(dialogs[0]).queryByText("save backup dir failed")).toBeNull();
  });

  it("broadcasts full conversation sync start failure to NotificationBanner without inline alert", async () => {
    startSyncMock.mockRejectedValueOnce(new Error("sync start rejected"));

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "conversations.sessions",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.fullSyncAction",
      }),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.fullSyncConfirmAction",
      }),
    );

    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("sync start rejected"),
          ),
      ).toBe(true),
    );
    expect(
      within(screen.getAllByRole("dialog")[0]).queryByRole("alert"),
    ).toBeNull();
  });

  it("broadcasts CLI tools install errors to NotificationBanner without replacing status message", async () => {
    const cliToolsService = await import("../../services/cliTools");
    vi.mocked(cliToolsService.getCliToolsStatus).mockResolvedValueOnce({
      bundled: true,
      installed: false,
      path_configured: false,
      update_available: false,
      install_dir: "/Users/demo/.local/bin",
      path_entry: "/Users/demo/.local/bin",
      shim_path: "/Users/demo/.local/bin/aiwc",
      bundled_cli_path:
        "/Applications/AssetIWeave.app/Contents/Resources/bundled-cli/cli/aiwc",
      installed_version: null,
      bundled_version: "0.7.0",
      shadowed_by: null,
      managed_by: null,
      message: "CLI tools ready to install",
    });
    vi.mocked(cliToolsService.installCliTools).mockRejectedValueOnce(
      new Error("cli permission denied"),
    );

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "general.storage",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    expect(await screen.findByText("CLI tools ready to install")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "settings.cli.install" }),
    );

    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" &&
              n.message?.includes("cli permission denied"),
          ),
      ).toBe(true),
    );
    expect(screen.getByText("CLI tools ready to install")).toBeTruthy();
    expect(
      within(screen.getByRole("dialog")).queryByText("cli permission denied"),
    ).toBeNull();
  });

  it("broadcasts adapter runtime refresh failure to NotificationBanner while preserving existing runtime statuses", async () => {
    const convService = await import("../../services/conversations");
    vi.mocked(convService.listConversationAdapterRuntimeStatuses)
      .mockResolvedValueOnce([
        {
          kind: "node",
          available: true,
          program: "/usr/local/bin/node",
          version: "v22.5.0",
          required_version: ">=20",
          error: null,
          hint: null,
        } as never,
      ])
      .mockRejectedValueOnce(new Error("runtime probe failed"));

    renderSettingsWithBanner({
      appShortcuts: [],
      initialPanel: "conversations.adapters",
      navigationModel,
      onAppShortcutsChange: vi.fn(),
      onClose: vi.fn(),
      onNavigationModelChange: vi.fn(),
      open: true,
    });

    expect(await screen.findByText("/usr/local/bin/node")).toBeTruthy();
    expect(screen.getByText("v22.5.0")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", {
        name: "settings.conversation.runtimeRefresh",
      }),
    );

    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("runtime probe failed"),
          ),
      ).toBe(true),
    );
    expect(screen.getByText("/usr/local/bin/node")).toBeTruthy();
    expect(screen.getByText("v22.5.0")).toBeTruthy();
    expect(
      within(screen.getByRole("dialog")).queryByText("runtime probe failed"),
    ).toBeNull();
    expect(screen.queryByText("settings.conversation.runtimeError")).toBeNull();
  });
});
