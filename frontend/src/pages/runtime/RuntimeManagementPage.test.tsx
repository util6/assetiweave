// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import { providerKeys } from "../../app/query/providerQueries";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { NotificationBanner } from "../../components/notifications/NotificationBanner";
import { TooltipProvider } from "../../components/ui/tooltip";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { useAppUiStore } from "../../store/ui/appUiStore";
import { builtinBrandIconSeed } from "../../store/brandIcons/brandIconSeed";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../store/brandIcons/brandIconStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { TaskView } from "../../types/taskCenter";
import type {
  AcpMarketCatalogView,
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { RuntimeManagementPage } from "./RuntimeManagementPage";

const mockTaskCenterState = vi.hoisted(() => ({
  activeTasks: [] as TaskView[],
  terminalTasks: [] as TaskView[],
}));

vi.mock("../../app/backgroundTasks/TaskCenterProvider", () => ({
  useOptionalTaskCenter: () => ({
    tasks: [
      ...mockTaskCenterState.activeTasks,
      ...mockTaskCenterState.terminalTasks,
    ],
    activeTasks: mockTaskCenterState.activeTasks,
    terminalTasks: mockTaskCenterState.terminalTasks,
    activeCount: mockTaskCenterState.activeTasks.length,
    failureCount: 0,
    selectedTaskId: null,
    setSelectedTaskId: vi.fn(),
    selectedTask: null,
    cancelTask: vi.fn(),
    retryTask: vi.fn(),
    clearTerminal: vi.fn(),
    refresh: vi.fn(),
    currentNotification: null,
    dismissNotification: vi.fn(),
    suppressTaskNotification: vi.fn(),
  }),
}));

const listProviderStatuses = vi.fn();
const listProviderInstances = vi.fn();
const listProviderRuntimes = vi.fn();
const registerCustomProviderRuntime = vi.fn();
const getAcpMarketCatalog = vi.fn();
const refreshAcpMarketCatalog = vi.fn();
const checkAcpMarketUpdates = vi.fn();
const installAcpMarketRuntime = vi.fn();
const upgradeAcpMarketRuntime = vi.fn();
const uninstallProviderRuntime = vi.fn();
const listAiBusinessBindings = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  listProviderStatuses: () => listProviderStatuses(),
  listProviderInstances: () => listProviderInstances(),
  listProviderRuntimes: () => listProviderRuntimes(),
  checkProviderRuntime: vi.fn(),
  setProviderInstanceEnabled: vi.fn(),
  updateProviderInstance: vi.fn(),
  deleteProviderInstance: vi.fn(),
  updateProviderInstanceModels: vi.fn(),
  updateProviderInstanceRuntimeParams: vi.fn(),
  updateProviderInstanceEnvVars: vi.fn(),
  updateProviderInstanceModelPreferences: vi.fn(),
  registerCustomProviderRuntime: (input: unknown) =>
    registerCustomProviderRuntime(input),
  getAcpMarketCatalog: () => getAcpMarketCatalog(),
  refreshAcpMarketCatalog: () => refreshAcpMarketCatalog(),
  checkAcpMarketUpdates: (agentId?: string) => checkAcpMarketUpdates(agentId),
  installAcpMarketRuntime: (agentId: string, distribution?: string) =>
    installAcpMarketRuntime(agentId, distribution),
  upgradeAcpMarketRuntime: (agentId: string, distribution?: string) =>
    upgradeAcpMarketRuntime(agentId, distribution),
  uninstallProviderRuntime: (driver: string, disableInstances?: boolean) =>
    uninstallProviderRuntime(driver, disableInstances),
}));

vi.mock("../../services/aiBindings", () => ({
  listAiBusinessBindings: () => listAiBusinessBindings(),
}));

const CLAUDE_STATUS: ProviderStatusSnapshot = {
  instance_id: "claude",
  driver: "claude",
  display_name: "Claude Code",
  enabled: true,
  installed: true,
  available: true,
  state: "ready",
  auth_status: "authenticated",
  version: "1.2.3",
  capabilities: {
    supports_streaming: true,
    supports_native_resume: true,
    probe_state: "confirmed",
  },
  models: [],
  checked_at: "2026-12-05T10:00:00Z",
};

const CLAUDE_INSTANCE: ProviderInstanceView = {
  instanceId: "claude",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Code",
  enabled: true,
  storageLayout: "native_primary",
  binaryOverridePath: null,
  launchArgs: [],
  defaultModel: null,
  driverConfig: { autoCompactAfter: 150_000, compactIdleThreads: "off" },
  envVars: [],
  modelPreferences: [],
};

const CLAUDE_WORK_INSTANCE: ProviderInstanceView = {
  instanceId: "claude-work",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude 工作号",
  enabled: false,
  storageLayout: "auth_overlay",
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  binaryPath: "/usr/local/bin/claude",
  version: "1.2.3",
  launchArgs: ["--verbose"],
  updatedAt: "2026-12-05T09:00:00Z",
};

const MARKET_CATALOG: AcpMarketCatalogView = {
  source: "remote",
  offline: false,
  fetchedAt: "2026-12-06T12:00:00Z",
  cachedAt: "2026-12-06T12:00:00Z",
  notice: null,
  entries: [
    {
      id: "kiro",
      name: "Kiro CLI",
      version: "3.7.0",
      description: "Kiro AI coding agent",
      repositoryUrl: "https://github.com/kirodotdev/Kiro",
      websiteUrl: "https://kiro.dev",
      authors: ["Kiro"],
      license: "Apache-2.0",
      licenseUrl: "https://github.com/kirodotdev/Kiro/blob/master/LICENSE",
      iconUrl:
        "https://cdn.agentclientprotocol.com/registry/v1/latest/kiro.svg",
      distributions: [
        {
          kind: "binary_archive",
          platform: "darwin-aarch64",
          platformMatched: true,
          availablePlatforms: ["darwin-aarch64", "linux-x86_64"],
          package: null,
          command: "./kiro-cli",
          hasSha256: true,
          size: 1024,
          args: ["acp"],
        },
      ],
      catalogTier: "registry",
      managedInstallSupported: true,
      builtinDriver: null,
      installGuideUrl: null,
      installed: true,
      managed: true,
      localVersion: "3.6.2",
      installedForm: "binary_archive",
      enabledInstances: 1,
      update: { state: "updateAvailable", latest: "3.7.0" },
    },
    {
      id: "gemini",
      name: "Gemini CLI",
      version: "0.71.1",
      description: "Google AI coding agent",
      repositoryUrl: null,
      websiteUrl: null,
      authors: [],
      license: null,
      licenseUrl: null,
      iconUrl: "https://example.com/gemini.svg",
      distributions: [
        {
          kind: "npx",
          platform: null,
          platformMatched: true,
          availablePlatforms: [],
          package: "@google/gemini-cli@0.71.1",
          command: null,
          hasSha256: false,
          size: null,
          args: ["--acp"],
        },
        {
          kind: "uvx",
          platform: null,
          platformMatched: true,
          availablePlatforms: [],
          package: "gemini-cli==0.71.1",
          command: null,
          hasSha256: false,
          size: null,
          args: ["--acp"],
        },
      ],
      catalogTier: "registry",
      managedInstallSupported: true,
      builtinDriver: null,
      installGuideUrl: null,
      installed: false,
      managed: false,
      localVersion: null,
      installedForm: null,
      enabledInstances: 0,
      update: null,
    },
  ],
};

/** 核心原生引擎条目：Codex 不受管安装，OpenCode 受管安装。 */
const CORE_ENTRIES: AcpMarketCatalogView["entries"] = [
  {
    id: "codex",
    name: "Codex",
    version: "",
    description: "OpenAI Codex 原生引擎，由官方安装器维护。",
    repositoryUrl: null,
    websiteUrl: null,
    authors: [],
    license: null,
    licenseUrl: null,
    iconUrl: null,
    distributions: [],
    catalogTier: "first_class",
    managedInstallSupported: false,
    builtinDriver: "codex",
    installGuideUrl: "https://developers.openai.com/codex/cli",
    installed: true,
    managed: false,
    localVersion: "1.2.3",
    installedForm: null,
    enabledInstances: 1,
    update: null,
  },
  {
    id: "opencode",
    name: "OpenCode",
    version: "2.4.5",
    description: "OpenCode ACP 引擎。",
    repositoryUrl: null,
    websiteUrl: null,
    authors: [],
    license: null,
    licenseUrl: null,
    iconUrl: null,
    distributions: [
      {
        kind: "npx",
        platform: null,
        platformMatched: true,
        availablePlatforms: [],
        package: "opencode-ai@2.4.5",
        command: null,
        hasSha256: false,
        size: null,
        args: [],
      },
    ],
    catalogTier: "first_class",
    managedInstallSupported: true,
    builtinDriver: "opencode",
    installGuideUrl: null,
    installed: false,
    managed: false,
    localVersion: null,
    installedForm: null,
    enabledInstances: 0,
    update: null,
  },
];

class StubResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function createTestQueryClient() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  });
  queryClient.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: { ...defaultSettings },
  });
  return queryClient;
}

const onOpenAccounts = vi.fn();
const onNavigateSubNav = vi.fn();

function renderPage(
  subNavId: "installed" | "market" | "bindings" = "installed",
  queryClient = createTestQueryClient(),
) {
  const i18n = createAppI18nSync("zh");
  const result = render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <TooltipProvider delayDuration={0}>
          <div data-testid="runtime-page-host">
            <RuntimeManagementPage
              activeSubNavId={subNavId}
              onNavigateSubNav={onNavigateSubNav}
              onOpenAccounts={onOpenAccounts}
            />
          </div>
          <NotificationBanner />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
  return { ...result, queryClient };
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", StubResizeObserver);
  useNotificationStore.getState().clear();
  useAppUiStore.getState().closeSettings();
  resetBrandIconRegistryForTests();
  onOpenAccounts.mockClear();
  onNavigateSubNav.mockClear();
  mockTaskCenterState.activeTasks = [];
  mockTaskCenterState.terminalTasks = [];
  listProviderStatuses.mockResolvedValue([CLAUDE_STATUS]);
  listProviderInstances.mockResolvedValue([CLAUDE_INSTANCE]);
  listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME]);
  listAiBusinessBindings.mockResolvedValue({ slots: [] });
  registerCustomProviderRuntime.mockResolvedValue({
    instanceId: "custom-acp-demo",
    driver: "generic_acp",
    runtimeDriver: "custom-acp-demo",
    displayName: "本地自研 ACP",
    enabled: true,
  });
  getAcpMarketCatalog.mockResolvedValue(MARKET_CATALOG);
  refreshAcpMarketCatalog.mockResolvedValue({
    id: "task-market-refresh",
    kind: "providerops",
    state: "running",
    title: "刷新 ACP 市场目录",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
  });
  checkAcpMarketUpdates.mockResolvedValue({
    id: "task-market-check",
    kind: "providerops",
    state: "running",
    title: "检查 ACP 运行时更新",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
  });
  installAcpMarketRuntime.mockResolvedValue({
    id: "task-install-gemini",
    kind: "providerops",
    state: "running",
    title: "安装 ACP 运行时 · gemini",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
  });
  upgradeAcpMarketRuntime.mockResolvedValue({
    id: "task-upgrade-kiro",
    kind: "providerops",
    state: "running",
    title: "升级 ACP 运行时 · kiro",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
  });
  uninstallProviderRuntime.mockResolvedValue({
    id: "task-uninstall-kiro",
    kind: "providerops",
    state: "running",
    title: "安全卸载运行时 · kiro",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: { cancellable: true, retryable: false, clearable: false },
    revision: 1,
  });
});

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

describe("runtime management workspace", () => {
  it("reduces 已装运行时 to one engine ledger row per driver", async () => {
    listProviderInstances.mockResolvedValue([
      CLAUDE_INSTANCE,
      CLAUDE_WORK_INSTANCE,
    ]);
    renderPage();

    // 一个驱动只占一行：两个账号实例不会在台账里裂成两行。
    expect(
      await screen.findByRole("button", { name: /Claude Code/ }),
    ).toBeTruthy();
    expect(
      screen.getAllByRole("button", { name: /Claude Code/ }),
    ).toHaveLength(1);
    expect(screen.getByText("启用账号 1")).toBeTruthy();

    expect(screen.getAllByText("系统环境").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("/usr/local/bin/claude")).toBeTruthy();
    expect(screen.getByText("--verbose")).toBeTruthy();
    expect(screen.getByText("1 个已启用 / 共 2 个")).toBeTruthy();

    // 账号级表单已彻底搬走：台账里不应再出现实例级面板。
    const pageHost = screen.getByTestId("runtime-page-host");
    expect(within(pageHost).queryByText("环境变量")).toBeNull();
    expect(within(pageHost).queryByText("模型管理")).toBeNull();
    expect(
      within(pageHost).queryByRole("button", { name: /单账号探活/ }),
    ).toBeNull();
  });

  it("keeps engines that have accounts but no runtime ledger row", async () => {
    listProviderInstances.mockResolvedValue([
      CLAUDE_INSTANCE,
      {
        instanceId: "opencode",
        driver: "generic_acp",
        runtimeDriver: "opencode",
        displayName: "OpenCode",
        enabled: true,
        storageLayout: "isolated_data",
      },
    ]);
    renderPage();

    expect(await screen.findByText("OpenCode")).toBeTruthy();
    expect(screen.getAllByText("未登记运行时").length).toBeGreaterThanOrEqual(1);
  });

  it("deep-links from the engine ledger into the accounts workspace filtered to that brand", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.click(
      screen.getByRole("button", { name: /在「账号」中查看该引擎/ }),
    );
    expect(onOpenAccounts).toHaveBeenCalledWith({ brand: "claude" });
  });

  it("deep-links from an AI business binding slot into the accounts workspace targeting the bound instance", async () => {
    listAiBusinessBindings.mockResolvedValue({
      slots: [
        {
          slot: "translation.card",
          workloadClass: "stateless_ephemeral",
          requiredCapabilities: [],
          providerInstanceId: "claude",
          modelId: null,
          repairReason: null,
          missingCapabilities: [],
          message: null,
          candidates: [
            {
              instanceId: "claude",
              displayName: "Claude Code",
              driver: "claude",
              driverLabel: "Claude Code",
              accountIdentifier: "claude@example.com",
              storageLayout: "native_primary",
              planLabel: null,
              isDefaultForDriver: true,
              quotaSummary: null,
              enabled: true,
              available: true,
              connected: true,
              probeState: "confirmed",
              selectable: true,
              missingCapabilities: [],
              unconfirmed: false,
              supportsEphemeralSession: false,
              supportsNativeSessionDelete: false,
              models: [],
              defaultModel: null,
            },
          ],
          hiddenCandidates: {
            total: 0,
            disabled: 0,
            unavailable: 0,
            disconnected: 0,
            unconfirmed: 0,
            capabilityMissing: 0,
          },
        },
      ],
    });

    renderPage("bindings");
    await screen.findAllByText("Claude Code");

    fireEvent.click(
      await screen.findByRole("button", { name: /在「账号」中查看/ }),
    );
    expect(onOpenAccounts).toHaveBeenCalledWith({ instanceId: "claude" });
  });

  it("validates custom ACP command fields locally, routes registration failure to NotificationBanner, and notifies on success", async () => {
    registerCustomProviderRuntime.mockRejectedValueOnce(
      new Error("可执行文件不存在"),
    );

    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(
      screen.getByRole("button", { name: /添加本地自定义 ACP 命令/ }),
    );

    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: /保存并登记/ }));
    expect(
      within(dialog).getByText("显示名称与可执行文件路径都不能为空。"),
    ).toBeTruthy();
    expect(registerCustomProviderRuntime).not.toHaveBeenCalled();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();

    fireEvent.change(screen.getByPlaceholderText("例如：本地自研 ACP"), {
      target: { value: "本地自研 ACP" },
    });
    fireEvent.change(screen.getByPlaceholderText("/usr/local/bin/my-acp"), {
      target: { value: "/usr/local/bin/my-acp" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: /保存并登记/ }));

    // 登记失败必须走全局通知广播站，而不是在页面里渲染顶部错误横幅。
    await waitFor(() => {
      expect(registerCustomProviderRuntime).toHaveBeenCalledWith({
        args: [],
        displayName: "本地自研 ACP",
        executable: "/usr/local/bin/my-acp",
      });
    });
    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(
        notifications.some(
          (item) => item.tone === "error" && item.message === "可执行文件不存在",
        ),
      ).toBe(true);
    });
    const pageHost = screen.getByTestId("runtime-page-host");
    expect(within(pageHost).queryByText("可执行文件不存在")).toBeNull();
  });

  it("switches to the ACP market view, filters entries, and triggers refresh/install/upgrade/uninstall", async () => {
    renderPage("market");

    expect(
      (await screen.findAllByText("Kiro CLI")).length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("Gemini CLI").length).toBeGreaterThanOrEqual(1);

    const toolbar = screen.getByRole("region", {
      name: "ACP 市场筛选与刷新工具栏",
    });
    expect(
      toolbar.nextElementSibling?.querySelector(
        '[id="resizable-group-runtime.market.columns"]',
      ),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /仅看可更新/ }));
    expect(screen.queryByRole("button", { name: /Gemini CLI/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /仅看可更新/ }));

    fireEvent.click(screen.getByRole("button", { name: /^npx$/ }));
    expect(screen.queryByRole("button", { name: /Kiro CLI/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    fireEvent.click(screen.getByRole("button", { name: /安装（npx）/ }));
    await waitFor(() => {
      expect(installAcpMarketRuntime).toHaveBeenCalledWith("gemini", "npx");
    });

    fireEvent.click(screen.getByRole("button", { name: /^全部$/ }));
    fireEvent.click(screen.getByRole("button", { name: /刷新目录/ }));
    await waitFor(() => {
      expect(refreshAcpMarketCatalog).toHaveBeenCalled();
    });

    fireEvent.click(screen.getByRole("button", { name: /Kiro CLI/ }));
    fireEvent.click(screen.getByRole("button", { name: /升级到 v3.7.0/ }));
    await waitFor(() => {
      expect(upgradeAcpMarketRuntime).toHaveBeenCalledWith(
        "kiro",
        "binary_archive",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: /安全卸载/ }));
    expect(
      await screen.findByRole("heading", { name: "安全卸载 ACP 运行时" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /确认安全卸载/ }));
    await waitFor(() => {
      expect(uninstallProviderRuntime).toHaveBeenCalledWith("kiro", true);
    });

    const pageHost = screen.getByTestId("runtime-page-host");
    expect(within(pageHost).queryByText(/已提交/)).toBeNull();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();
    expect(useNotificationStore.getState().notifications).toEqual([]);
  });

  it("renders unified inline SVG brand badges in ACP market without external <img> tags", async () => {
    publishBrandIconRegistry([
      ...builtinBrandIconSeed(),
      {
        brandKey: "cline",
        displayName: "Cline",
        aliases: [],
        accentColor: "#0EA5E9",
        legacyIcon: "CL",
        svgContent: '<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"/></svg>',
        source: "acp_market",
        sourceUrl:
          "https://cdn.agentclientprotocol.com/registry/v1/latest/cline.svg",
        contentHash: "hash-cline",
        updatedAt: "2026-12-09T00:00:00Z",
        customized: false,
      },
    ]);
    getAcpMarketCatalog.mockResolvedValue({
      ...MARKET_CATALOG,
      entries: [
        ...MARKET_CATALOG.entries,
        {
          ...MARKET_CATALOG.entries[1],
          id: "cline",
          name: "Cline",
          iconUrl:
            "https://cdn.agentclientprotocol.com/registry/v1/latest/cline.svg",
        },
        {
          ...MARKET_CATALOG.entries[1],
          id: "dirac",
          name: "Dirac",
          iconUrl: null,
        },
      ],
    });

    renderPage("market");
    await screen.findAllByText("Kiro CLI");

    expect(document.querySelectorAll("img").length).toBe(0);

    const clineRow = screen.getByRole("button", { name: /Cline/ });
    expect(clineRow.querySelector("svg")).toBeTruthy();

    const diracRow = screen.getByRole("button", { name: /Dirac/ });
    expect(within(diracRow).getByText("Di")).toBeTruthy();
    fireEvent.click(diracRow);
    expect(screen.getAllByText("Di").length).toBeGreaterThanOrEqual(2);

    fireEvent.click(clineRow);
    expect(document.querySelectorAll("img").length).toBe(0);
    expect(clineRow.querySelector("svg")).toBeTruthy();
  });

  it("shows offline explanation in source badge tooltip without inline banner and disables only the conflicting target during an active maintenance task", async () => {
    getAcpMarketCatalog.mockResolvedValue({
      ...MARKET_CATALOG,
      source: "cached_offline",
      offline: true,
      cachedAt: "2026-12-06T08:00:00Z",
    });
    mockTaskCenterState.activeTasks = [
      {
        id: "task-kiro-active",
        kind: "providerops",
        category: "provider/ops",
        title: "升级 ACP 运行时 · kiro",
        state: "running",
        stages: [
          {
            id: "provider_runtime_install",
            name: "落盘激活运行时",
            status: "running",
            progress: { current: 1, total: 2 },
            metrics: [],
            failures: [],
            metadata: { action: "upgrade", agentId: "kiro", driver: "kiro" },
          },
        ],
        metrics: [],
        failures: [],
        capabilities: { cancellable: true, retryable: false, clearable: false },
        revision: 2,
      },
    ];

    renderPage("market");

    const pageHost = screen.getByTestId("runtime-page-host");
    const sourceBadge = await within(pageHost).findByText("离线本地缓存");
    expect(within(pageHost).queryByText(/当前展示离线本地缓存/)).toBeNull();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();

    fireEvent.pointerEnter(sourceBadge);
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toContain("当前展示离线本地缓存");
    fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.getAllByText(/落盘激活运行时/).length).toBeGreaterThanOrEqual(
      1,
    );

    const upgradeBtn = screen.getByRole("button", {
      name: /升级到 v3.7.0/,
    }) as HTMLButtonElement;
    expect(upgradeBtn.disabled).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    const installGeminiBtn = screen.getByRole("button", {
      name: /安装（npx）/,
    }) as HTMLButtonElement;
    expect(installGeminiBtn.disabled).toBe(false);
  });

  it("shows builtin snapshot explanation in source badge tooltip and sends deduplicated warning notification for real degraded catalog notice", async () => {
    getAcpMarketCatalog.mockResolvedValue({
      ...MARKET_CATALOG,
      source: "builtin_fallback",
      offline: true,
      cachedAt: null,
      notice: null,
    });

    const { queryClient } = renderPage("market");

    const pageHost = screen.getByTestId("runtime-page-host");
    const builtinBadge = await within(pageHost).findByText("离线内置快照");
    expect(within(pageHost).queryByText(/随包内置/)).toBeNull();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();

    fireEvent.pointerEnter(builtinBadge);
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toContain(
      "当前展示随包内置的 ACP 快照（离线兜底）",
    );
    fireEvent.keyDown(window, { key: "Escape" });

    getAcpMarketCatalog.mockResolvedValue({
      ...MARKET_CATALOG,
      source: "cached_offline",
      offline: true,
      notice: "上游注册表请求超时",
    });
    await queryClient.invalidateQueries({ queryKey: providerKeys.acpMarket() });

    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(
      within(region).getByText("当前处于降级缓存态：上游注册表请求超时"),
    ).toBeTruthy();
    expect(
      region.querySelectorAll('.ui-notification[data-tone="warning"]'),
    ).toHaveLength(1);
    expect(within(pageHost).queryByText(/上游注册表请求超时/)).toBeNull();

    await queryClient.invalidateQueries({ queryKey: providerKeys.acpMarket() });
    await waitFor(() => {
      expect(getAcpMarketCatalog).toHaveBeenCalledTimes(3);
    });
    expect(
      screen
        .getByRole("region", { name: "通知消息" })
        .querySelectorAll('.ui-notification[data-tone="warning"]'),
    ).toHaveLength(1);
  });

  it("does not render inline background task failure banner in ACP market detail panel for terminal task failures", async () => {
    mockTaskCenterState.terminalTasks = [
      {
        id: "task-kiro-fail",
        kind: "providerops",
        category: "provider/ops",
        title: "安全卸载运行时 · kiro",
        state: "failed",
        outcome: "failure",
        stages: [
          {
            id: "provider_runtime_preflight",
            name: "检查会话与实例占用",
            status: "failed",
            metrics: [],
            failures: [],
            metadata: { action: "uninstall", driver: "kiro" },
          },
        ],
        metrics: [],
        failures: [
          {
            code: "runtime_active_sessions",
            message:
              "活跃会话租约占用，已安全拦截卸载（kiro 当前仍有 1 个活跃会话正在运行）。",
            stage: "provider_runtime_preflight",
            retryable: true,
            timestamp: "2026-12-06T12:01:00Z",
          },
        ],
        capabilities: { cancellable: false, retryable: true, clearable: true },
        revision: 3,
      },
    ];

    renderPage("market");

    expect(
      (await screen.findAllByText("Kiro CLI")).length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText(/活跃会话租约占用，已安全拦截卸载/)).toBeNull();
    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();
  });

  it("broadcasts formatted submission errors via NotificationBanner without inline banners in ACP market", async () => {
    refreshAcpMarketCatalog.mockRejectedValueOnce(
      new Error("network unreachable"),
    );
    checkAcpMarketUpdates.mockRejectedValueOnce(new Error("registry 503"));
    uninstallProviderRuntime.mockRejectedValueOnce(
      new Error("runtime_active_sessions: 1 active"),
    );
    installAcpMarketRuntime.mockRejectedValueOnce(
      new Error("runtime_host_missing: npx is required on this host"),
    );

    renderPage("market");
    await screen.findAllByText("Kiro CLI");

    const pageHost = screen.getByTestId("runtime-page-host");

    fireEvent.click(screen.getByRole("button", { name: /刷新目录/ }));
    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(await within(region).findByText("network unreachable")).toBeTruthy();
    expect(
      region.querySelector('.ui-notification[data-tone="error"]'),
    ).toBeTruthy();
    expect(within(pageHost).queryByText("network unreachable")).toBeNull();

    const toolbar = screen.getByRole("region", {
      name: "ACP 市场筛选与刷新工具栏",
    });
    fireEvent.click(within(toolbar).getByRole("button", { name: /检查更新/ }));
    expect(await within(region).findByText("registry 503")).toBeTruthy();
    expect(within(pageHost).queryByText("registry 503")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Kiro CLI/ }));
    fireEvent.click(screen.getByRole("button", { name: /安全卸载/ }));
    fireEvent.click(
      await screen.findByRole("button", { name: /确认安全卸载/ }),
    );
    expect(
      await within(region).findByText(/活跃会话租约占用，已安全拦截卸载/),
    ).toBeTruthy();
    expect(
      within(pageHost).queryByText(/活跃会话租约占用，已安全拦截卸载/),
    ).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    fireEvent.click(screen.getByRole("button", { name: /安装（npx）/ }));
    expect(
      await within(region).findByText(/宿主缺少所需的包运行器/),
    ).toBeTruthy();
    expect(within(pageHost).queryByText(/宿主缺少所需的包运行器/)).toBeNull();
  });

  it("keeps toolbar and other entries interactive during a single-agent update check", async () => {
    mockTaskCenterState.activeTasks = [
      {
        id: "task-kiro-single-check",
        kind: "providerops",
        category: "provider/ops",
        title: "检查 ACP 运行时更新",
        state: "running",
        stages: [
          {
            id: "provider_market_fetch",
            name: "拉取 ACP 注册表",
            status: "running",
            metrics: [],
            failures: [],
            metadata: { action: "check_updates", agentId: "kiro" },
          },
        ],
        metrics: [],
        failures: [],
        capabilities: { cancellable: true, retryable: false, clearable: false },
        revision: 1,
      },
    ];

    renderPage("market");
    await screen.findAllByText("Kiro CLI");

    expect(
      (
        (await screen.findByRole("button", {
          name: "刷新目录",
        })) as HTMLButtonElement
      ).disabled,
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    expect(
      (screen.getByRole("button", { name: /安装（npx）/ }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
  });

  it("invalidates global provider caches including acpMarket when a ProviderOps task terminates", async () => {
    const queryClient = createTestQueryClient();
    queryClient.setQueryData(providerKeys.statuses(), [CLAUDE_STATUS]);
    queryClient.setQueryData(providerKeys.instances(), [CLAUDE_INSTANCE]);
    queryClient.setQueryData(providerKeys.runtimes(), [CLAUDE_RUNTIME]);
    queryClient.setQueryData(providerKeys.acpMarket(), MARKET_CATALOG);

    const task: TaskView = {
      id: "task-probe-1",
      kind: "ProviderOps",
      category: "provider/ops",
      title: "运行时探活",
      state: "succeeded",
      outcome: "success",
      stages: [],
      metrics: [],
      failures: [],
      capabilities: {
        cancellable: false,
        retryable: false,
        clearable: true,
      },
      revision: 1,
      change_class: "structural",
    };

    await taskInvalidationRegistry.trigger(task, queryClient);

    expect(
      queryClient.getQueryState(providerKeys.statuses())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(providerKeys.instances())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(providerKeys.runtimes())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(providerKeys.acpMarket())?.isInvalidated,
    ).toBe(true);
  });

  it("renders the standard workspace shell with no second in-page view switcher", async () => {
    const { container } = renderPage("installed");
    await screen.findAllByText("Claude Code");

    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    // 顶部 SubNavigation 接管三视图后，页面内不得再出现第二排标签条。
    expect(screen.queryByRole("tablist", { name: "运行时视图切换" })).toBeNull();
    expect(screen.queryByText("运行时管理", { selector: "span" })).toBeNull();
    const pageHost = screen.getByTestId("runtime-page-host");
    expect(
      within(pageHost).queryByRole("button", { name: /ACP 市场/ }),
    ).toBeNull();
    expect(
      within(pageHost).queryByRole("button", { name: /AI 业务绑定/ }),
    ).toBeNull();
    // 唯一 primary 滚动面驱动页头折叠。
    expect(
      container.querySelectorAll('[data-scroll-role="primary"]'),
    ).toHaveLength(1);
  });

  it("routes a requested deep-link tab to the matching sub page", async () => {
    renderPage("installed");
    await screen.findAllByText("Claude Code");

    act(() => {
      useAppUiStore.getState().requestRuntimeTab("bindings");
    });

    await waitFor(() => {
      expect(onNavigateSubNav).toHaveBeenCalledWith("bindings");
    });
    expect(useAppUiStore.getState().runtimeRequestedTab).toBeNull();
  });

  it("keeps AppBrandBadge on the default brand tone instead of the monochrome theme tone", async () => {
    publishBrandIconRegistry([
      ...builtinBrandIconSeed(),
      {
        brandKey: "claude",
        displayName: "Claude Code",
        aliases: [],
        accentColor: "#0EA5E9",
        legacyIcon: "CC",
        svgContent: '<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"/></svg>',
        source: "acp_market",
        sourceUrl: "https://cdn.agentclientprotocol.com/registry/v1/latest/claude.svg",
        contentHash: "hash-claude",
        updatedAt: "2026-12-09T00:00:00Z",
        customized: false,
      },
    ]);

    renderPage("installed");
    const row = await screen.findByRole("button", { name: /Claude Code/ });
    const badge = row.querySelector("span[aria-hidden=\'true\']");
    expect(badge).toBeTruthy();
    // tone="theme" 会抹掉品牌色并追加 text-primary；默认 brand 必须保留内联品牌色。
    expect(badge?.className).not.toContain("text-primary");
    expect((badge as HTMLElement).getAttribute("style")).toContain("color:");
  });

  it("splits the ACP market into core native engines and the official registry, hiding empty regions", async () => {
    getAcpMarketCatalog.mockResolvedValue({
      ...MARKET_CATALOG,
      entries: [...CORE_ENTRIES, ...MARKET_CATALOG.entries],
    });

    renderPage("market");
    await screen.findAllByText("Codex");

    const coreHeading = screen.getByText("核心原生引擎（五大主力）");
    const registryHeading = screen.getByText("官方 ACP 注册表（CDN）");
    expect(coreHeading).toBeTruthy();
    expect(registryHeading).toBeTruthy();

    // 核心区在注册表区之上。
    expect(
      coreHeading.compareDocumentPosition(registryHeading) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    // Codex 不受管安装：只给系统环境探测、官方指引与深链，绝不给安装入口，也不误标「无可用分发包」。
    const codexRow = screen.getByRole("button", { name: /Codex/ });
    expect(within(codexRow).getByText("原生核心驱动")).toBeTruthy();
    expect(within(codexRow).queryByText("无可用分发包")).toBeNull();
    fireEvent.click(codexRow);
    expect(await screen.findByText("已探测到系统环境")).toBeTruthy();
    const guide = screen.getByRole("link", { name: /官方安装指引/ });
    expect(guide.getAttribute("href")).toBe(
      "https://developers.openai.com/codex/cli",
    );
    expect(screen.getByRole("button", { name: /重新探测/ })).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /在「已装运行时」中查看/ }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: /在「账号」中查看/ }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: /安装（npx）/ })).toBeNull();

    // OpenCode 仍保留完整受管安装能力。
    fireEvent.click(screen.getByRole("button", { name: /OpenCode/ }));
    expect(
      await screen.findByRole("button", { name: /安装（npx）/ }),
    ).toBeTruthy();

    // 搜索统一作用于两个分区：只剩核心区时注册表区自动隐藏，反之亦然。
    fireEvent.change(screen.getByLabelText("搜索 ACP 市场条目"), {
      target: { value: "codex" },
    });
    expect(screen.getByText("核心原生引擎（五大主力）")).toBeTruthy();
    expect(screen.queryByText("官方 ACP 注册表（CDN）")).toBeNull();

    fireEvent.change(screen.getByLabelText("搜索 ACP 市场条目"), {
      target: { value: "kiro" },
    });
    expect(screen.queryByText("核心原生引擎（五大主力）")).toBeNull();
    expect(screen.getByText("官方 ACP 注册表（CDN）")).toBeTruthy();
  });
});
