// @vitest-environment jsdom

import {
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
const checkProviderRuntime = vi.fn();
const setProviderInstanceEnabled = vi.fn();
const updateProviderInstanceModels = vi.fn();
const updateProviderInstanceRuntimeParams = vi.fn();
const updateProviderInstanceEnvVars = vi.fn();
const updateProviderInstanceModelPreferences = vi.fn();
const registerCustomProviderRuntime = vi.fn();
const getAcpMarketCatalog = vi.fn();
const refreshAcpMarketCatalog = vi.fn();
const checkAcpMarketUpdates = vi.fn();
const installAcpMarketRuntime = vi.fn();
const upgradeAcpMarketRuntime = vi.fn();
const uninstallProviderRuntime = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  listProviderStatuses: () => listProviderStatuses(),
  listProviderInstances: () => listProviderInstances(),
  listProviderRuntimes: () => listProviderRuntimes(),
  checkProviderRuntime: (id: string) => checkProviderRuntime(id),
  setProviderInstanceEnabled: (id: string, enabled: boolean) =>
    setProviderInstanceEnabled(id, enabled),
  updateProviderInstanceModels: (
    id: string,
    models: { slug: string; displayName?: string | null }[],
  ) => updateProviderInstanceModels(id, models),
  updateProviderInstanceRuntimeParams: (input: unknown) =>
    updateProviderInstanceRuntimeParams(input),
  updateProviderInstanceEnvVars: (id: string, vars: unknown) =>
    updateProviderInstanceEnvVars(id, vars),
  updateProviderInstanceModelPreferences: (id: string, prefs: unknown) =>
    updateProviderInstanceModelPreferences(id, prefs),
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
  capabilities: { supports_streaming: true, supports_native_resume: true },
  models: [
    { slug: "sonnet", name: "Sonnet", is_default: true },
    { slug: "opus", name: "Opus" },
  ],
  checked_at: "2026-12-05T10:00:00Z",
};

const CLAUDE_INSTANCE: ProviderInstanceView = {
  instanceId: "claude",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Code",
  enabled: true,
  binaryOverridePath: null,
  launchArgs: [],
  defaultModel: null,
  driverConfig: { autoCompactAfter: 150_000, compactIdleThreads: "off" },
  envVars: [],
  modelPreferences: [],
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  version: "1.2.3",
  launchArgs: [],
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
      licenseUrl: "https://github.com/kirodotdev/Kiro/blob/main/LICENSE",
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
      websiteUrl: "https://github.com/google-gemini/gemini-cli",
      authors: [],
      license: null,
      licenseUrl: null,
      // Deliberately non-CDN: proves the row falls back to the monogram.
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
      installed: false,
      managed: false,
      localVersion: null,
      installedForm: null,
      enabledInstances: 0,
      update: null,
    },
  ],
};

class StubResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  });
}

function renderPage(queryClient = createTestQueryClient()) {
  const result = render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider>
        <RuntimeManagementPage />
      </I18nProvider>
    </QueryClientProvider>,
  );
  return { ...result, queryClient };
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", StubResizeObserver);
  mockTaskCenterState.activeTasks = [];
  mockTaskCenterState.terminalTasks = [];
  listProviderStatuses.mockResolvedValue([CLAUDE_STATUS]);
  listProviderInstances.mockResolvedValue([CLAUDE_INSTANCE]);
  listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME]);
  checkProviderRuntime.mockResolvedValue({ id: "task-1" });
  setProviderInstanceEnabled.mockResolvedValue(CLAUDE_STATUS);
  updateProviderInstanceModels.mockResolvedValue(CLAUDE_STATUS);
  updateProviderInstanceRuntimeParams.mockResolvedValue({
    instance: CLAUDE_INSTANCE,
    binaryPathExists: true,
  });
  updateProviderInstanceEnvVars.mockResolvedValue(CLAUDE_INSTANCE);
  updateProviderInstanceModelPreferences.mockResolvedValue([]);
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
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

describe("runtime management workspace", () => {
  it("lands on the installed view and lists the built-in provider", async () => {
    renderPage();
    const matches = await screen.findAllByText("Claude Code");
    expect(matches.length).toBeGreaterThanOrEqual(2);
  });

  it("switches to the ACP market view, filters entries, and triggers refresh/install/upgrade/uninstall", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));

    expect((await screen.findAllByText("Kiro CLI")).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("Gemini CLI").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(/Claude、Codex、Antigravity/)).toBeTruthy();

    // 筛选「仅看可更新」只保留 Kiro CLI
    fireEvent.click(screen.getByRole("button", { name: /仅看可更新/ }));
    expect(screen.queryByRole("button", { name: /Gemini CLI/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /仅看可更新/ }));

    // 按分发方式「npx」筛选并安装 Gemini CLI
    fireEvent.click(screen.getByRole("button", { name: /^npx$/ }));
    expect(screen.queryByRole("button", { name: /Kiro CLI/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    fireEvent.click(screen.getByRole("button", { name: /安装（npx）/ }));
    await waitFor(() => {
      expect(installAcpMarketRuntime).toHaveBeenCalledWith("gemini", "npx");
    });

    // 切回「全部」，触发刷新目录与 Kiro CLI 升级/安全卸载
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
  });

  it("renders only trusted CDN icons and falls back to the monogram otherwise", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));
    await screen.findAllByText("Kiro CLI");

    const trusted = document.querySelector(
      'img[src="https://cdn.agentclientprotocol.com/registry/v1/latest/kiro.svg"]',
    );
    expect(trusted).toBeTruthy();
    // A non-CDN icon URL is never turned into an <img>; the row keeps its badge.
    expect(
      document.querySelector('img[src="https://example.com/gemini.svg"]'),
    ).toBeNull();
    expect(screen.getAllByText("GE").length).toBeGreaterThanOrEqual(1);
  });

  it("shows offline notice and disables only the conflicting target during an active maintenance task", async () => {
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

    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));

    expect(await screen.findByText(/当前展示离线本地缓存/)).toBeTruthy();
    expect(screen.getAllByText(/落盘激活运行时/).length).toBeGreaterThanOrEqual(
      1,
    );

    // Kiro 冲突操作被局部禁用
    const upgradeBtn = screen.getByRole("button", {
      name: /升级到 v3.7.0/,
    }) as HTMLButtonElement;
    expect(upgradeBtn.disabled).toBe(true);

    // 不锁死浏览其他条目：切到 Gemini CLI 时其安装按钮保持可点
    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    const installGeminiBtn = screen.getByRole("button", {
      name: /安装（npx）/,
    }) as HTMLButtonElement;
    expect(installGeminiBtn.disabled).toBe(false);
  });

  it("renders structured diagnostics for active session lease block and missing runner", async () => {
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
        capabilities: { cancellable: false, retryable: false, clearable: true },
        revision: 3,
      },
    ];

    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));

    expect(await screen.findByText(/活跃会话租约占用，已安全拦截卸载/)).toBeTruthy();

    // 若之后该目标有更晚的成功任务，旧失败横幅应自动消退
    mockTaskCenterState.terminalTasks = [
      ...mockTaskCenterState.terminalTasks,
      {
        id: "task-kiro-ok",
        kind: "providerops",
        category: "provider/ops",
        title: "安全卸载运行时 · kiro",
        state: "succeeded",
        outcome: "success",
        finishedAt: "2026-12-06T12:05:00Z",
        stages: [
          {
            id: "provider_runtime_remove",
            name: "移除受管版本目录",
            status: "succeeded",
            metrics: [],
            failures: [],
            metadata: { action: "uninstall", driver: "kiro" },
          },
        ],
        metrics: [],
        failures: [],
        capabilities: { cancellable: false, retryable: false, clearable: true },
        revision: 4,
      },
    ];
    cleanup();
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));
    expect(screen.queryByText(/活跃会话租约占用，已安全拦截卸载/)).toBeNull();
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

    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));

    expect(
      (
        (await screen.findByRole("button", {
          name: "刷新目录",
        })) as HTMLButtonElement
      ).disabled,
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: /Gemini CLI/ }));
    expect(
      (
        screen.getByRole("button", { name: /安装（npx）/ }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });

  it("syncs managed ACP update/upgrade/uninstall actions into the installed detail panel", async () => {
    const kiroInstance: ProviderInstanceView = {
      instanceId: "kiro",
      driver: "generic_acp",
      runtimeDriver: "kiro",
      displayName: "Kiro CLI",
      enabled: true,
    };
    const kiroRuntime: ProviderRuntimeView = {
      driver: "kiro",
      source: "managed",
      form: "binary_archive",
      version: "3.6.2",
      launchArgs: ["acp"],
      updatedAt: "2026-12-05T09:00:00Z",
    };
    const kiroStatus: ProviderStatusSnapshot = {
      instance_id: "kiro",
      driver: "generic_acp",
      display_name: "Kiro CLI",
      enabled: true,
      installed: true,
      available: true,
      state: "ready",
      auth_status: "unknown",
      version: "3.6.2",
      checked_at: "2026-12-05T10:00:00Z",
    };
    listProviderStatuses.mockResolvedValue([CLAUDE_STATUS, kiroStatus]);
    listProviderInstances.mockResolvedValue([CLAUDE_INSTANCE, kiroInstance]);
    listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME, kiroRuntime]);

    renderPage();
    const kiroRow = await screen.findByRole("button", { name: /Kiro CLI/ });
    fireEvent.click(kiroRow);

    expect(await screen.findByRole("button", { name: /检查更新/ })).toBeTruthy();
    const upgradeBtn = screen.getByRole("button", { name: /一键升级 \(v3.7.0\)/ });
    fireEvent.click(upgradeBtn);
    await waitFor(() => {
      expect(upgradeAcpMarketRuntime).toHaveBeenCalledWith(
        "kiro",
        "binary_archive",
      );
    });
  });

  it("shows merged source / update badges and the model list", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    expect(screen.getAllByText("系统环境").length).toBeGreaterThanOrEqual(2);
    expect(screen.getAllByText("已是最新").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(/握手发现 2/)).toBeTruthy();
    expect(screen.getByText("Sonnet")).toBeTruthy();
  });

  it("runs the probe through the service layer", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /主动探活/ }));
    await waitFor(() => {
      expect(checkProviderRuntime).toHaveBeenCalledWith("claude");
    });
  });

  it("toggles the instance enablement", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /停用运行时/ }));
    await waitFor(() => {
      expect(setProviderInstanceEnabled).toHaveBeenCalledWith("claude", false);
    });
  });

  it("registers a local custom ACP command from the dialog", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(
      screen.getByRole("button", { name: /添加本地自定义 ACP 命令/ }),
    );

    fireEvent.change(screen.getByPlaceholderText("例如：本地自研 ACP"), {
      target: { value: "本地自研 ACP" },
    });
    fireEvent.change(screen.getByPlaceholderText("/usr/local/bin/my-acp"), {
      target: { value: "/usr/local/bin/my-acp" },
    });
    fireEvent.change(screen.getByPlaceholderText("--stdio"), {
      target: { value: "--stdio --verbose" },
    });
    fireEvent.click(screen.getByRole("button", { name: /保存并登记/ }));

    await waitFor(() => {
      expect(registerCustomProviderRuntime).toHaveBeenCalledWith({
        args: ["--stdio", "--verbose"],
        displayName: "本地自研 ACP",
        executable: "/usr/local/bin/my-acp",
      });
    });
  });

  it("saves structured custom models (slug + display name)", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.click(screen.getByRole("button", { name: /新增模型/ }));
    fireEvent.change(screen.getByLabelText("模型 Slug"), {
      target: { value: "my-private-model" },
    });
    fireEvent.change(screen.getByLabelText("显示名称"), {
      target: { value: "私有模型" },
    });

    fireEvent.click(screen.getByRole("button", { name: /保存自定义模型/ }));

    await waitFor(() => {
      expect(updateProviderInstanceModels).toHaveBeenCalledWith("claude", [
        { slug: "my-private-model", displayName: "私有模型" },
      ]);
    });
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

  it("merges generic_acp instance and custom runtime under a single 自定义命令 badge", async () => {
    const customInstance: ProviderInstanceView = {
      instanceId: "custom-acp-demo",
      driver: "generic_acp",
      runtimeDriver: "custom-acp-demo",
      displayName: "本地自研 ACP",
      enabled: true,
    };
    const customRuntime: ProviderRuntimeView = {
      driver: "custom-acp-demo",
      source: "system_path",
      form: "custom_command",
      binaryPath: "/Users/demo/bin/my-acp",
      version: null,
      launchArgs: ["--stdio"],
      updatedAt: "2026-12-05T09:05:00Z",
    };
    const customStatus: ProviderStatusSnapshot = {
      instance_id: "custom-acp-demo",
      driver: "generic_acp",
      display_name: "本地自研 ACP",
      enabled: true,
      installed: true,
      available: true,
      state: "ready",
      auth_status: "unknown",
      checked_at: "2026-12-05T10:05:00Z",
    };

    listProviderStatuses.mockResolvedValue([CLAUDE_STATUS, customStatus]);
    listProviderInstances.mockResolvedValue([CLAUDE_INSTANCE, customInstance]);
    listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME, customRuntime]);

    renderPage();
    const rowButton = (
      await screen.findByRole("button", { name: /本地自研 ACP/ })
    ) as HTMLButtonElement;

    expect(screen.getAllByRole("button", { name: /本地自研 ACP/ })).toHaveLength(
      1,
    );
    expect(within(rowButton).getAllByText("自定义命令")).toHaveLength(1);

    fireEvent.click(rowButton);
    expect(await screen.findByText("~/bin/my-acp")).toBeTruthy();
  });

  it("saves launch arguments through the runtime-params patch service", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.change(screen.getByLabelText("附加启动参数"), {
      target: { value: "--debug\n--max-turns 5" },
    });
    fireEvent.change(screen.getByLabelText("可执行文件路径"), {
      target: { value: "/opt/homebrew/bin/claude" },
    });

    fireEvent.click(screen.getByRole("button", { name: /保存配置/ }));

    await waitFor(() => {
      expect(updateProviderInstanceRuntimeParams).toHaveBeenCalledWith(
        expect.objectContaining({
          instanceId: "claude",
          binaryOverridePath: "/opt/homebrew/bin/claude",
          launchArgs: ["--debug", "--max-turns 5"],
        }),
      );
    });
  });

  it("saves and immediately probes from the launch params block", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.change(screen.getByLabelText("附加启动参数"), {
      target: { value: "--verbose" },
    });
    fireEvent.click(screen.getByRole("button", { name: /保存并立即探活/ }));

    await waitFor(() => {
      expect(updateProviderInstanceRuntimeParams).toHaveBeenCalled();
      expect(checkProviderRuntime).toHaveBeenCalledWith("claude");
    });
  });

  it("masks sensitive env rows and never sends stored plaintext", async () => {
    listProviderInstances.mockResolvedValue([
      {
        ...CLAUDE_INSTANCE,
        envVars: [
          {
            name: "OPENAI_API_KEY",
            value: "",
            sensitive: true,
            hasSecret: true,
          },
        ],
      },
    ]);
    renderPage();
    await screen.findAllByText("Claude Code");

    expect(screen.getByText("敏感")).toBeTruthy();
    expect(
      screen.getByPlaceholderText("已保存（留空则保留原值）"),
    ).toBeTruthy();
    // A password field never carries the stored secret.
    expect(
      (screen.getByLabelText("环境变量值") as HTMLInputElement).value,
    ).toBe("");

    fireEvent.click(screen.getByRole("button", { name: /保存环境变量/ }));

    await waitFor(() => {
      expect(updateProviderInstanceEnvVars).toHaveBeenCalledWith("claude", [
        { name: "OPENAI_API_KEY", value: "", sensitive: true },
      ]);
    });
  });

  it("offers a live model search once the catalog reaches eight entries", async () => {
    const models = Array.from({ length: 9 }, (_, index) => ({
      slug: `model-${index}`,
      name: `Model ${index}`,
    }));
    listProviderStatuses.mockResolvedValue([
      { ...CLAUDE_STATUS, models },
    ]);
    renderPage();
    await screen.findAllByText("Claude Code");

    expect(screen.getByLabelText("搜索模型")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("搜索模型"), {
      target: { value: "model-3" },
    });
    expect(screen.getByText("Model 3")).toBeTruthy();
    expect(screen.queryByText("Model 1")).toBeNull();
  });

  it("reorders the model the user pointed at even while a search filters the list", async () => {
    // Interleaved catalog so the filtered neighbours are not adjacent in the full list:
    // searching "alpha" leaves a0, a1, a2, … with b0, b1 between them.
    const models = [
      "alpha-0",
      "beta-0",
      "alpha-1",
      "beta-1",
      "alpha-2",
      "beta-2",
      "alpha-3",
      "beta-3",
      "alpha-4",
    ].map((slug) => ({ slug, name: slug }));
    listProviderStatuses.mockResolvedValue([{ ...CLAUDE_STATUS, models }]);
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.change(screen.getByLabelText("搜索模型"), {
      target: { value: "alpha" },
    });
    expect(screen.queryByText("beta-0")).toBeNull();

    // Up: alpha-2 must trade places with alpha-1, not with the hidden-between beta rows.
    fireEvent.click(screen.getByRole("button", { name: /上移 alpha-2/ }));
    fireEvent.click(screen.getByRole("button", { name: /保存模型偏好/ }));
    await waitFor(() => {
      const calls = updateProviderInstanceModelPreferences.mock.calls;
      const [instanceId, saved] = calls[calls.length - 1] ?? [];
      expect(instanceId).toBe("claude");
      expect(saved.map((entry: { slug: string }) => entry.slug)).toEqual([
        "alpha-0",
        "beta-0",
        "alpha-2",
        "beta-1",
        "alpha-1",
        "beta-2",
        "alpha-3",
        "beta-3",
        "alpha-4",
      ]);
    });

    // Down: alpha-0's visible successor is alpha-2 (beta-0 sits between them in the
    // full list), so only those two may swap.
    fireEvent.click(screen.getByRole("button", { name: /下移 alpha-0/ }));
    fireEvent.click(screen.getByRole("button", { name: /保存模型偏好/ }));
    await waitFor(() => {
      const calls = updateProviderInstanceModelPreferences.mock.calls;
      const [, saved] = calls[calls.length - 1] ?? [];
      expect(saved.map((entry: { slug: string }) => entry.slug)).toEqual([
        "alpha-2",
        "beta-0",
        "alpha-0",
        "beta-1",
        "alpha-1",
        "beta-2",
        "alpha-3",
        "beta-3",
        "alpha-4",
      ]);
    });
  });

  it("persists favorite / hidden / order preferences", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    fireEvent.click(screen.getByRole("button", { name: /收藏 sonnet/ }));
    fireEvent.click(screen.getByRole("button", { name: /保存模型偏好/ }));

    await waitFor(() => {
      expect(updateProviderInstanceModelPreferences).toHaveBeenCalledWith(
        "claude",
        [
          { slug: "sonnet", favorite: true, hidden: false },
          { slug: "opus", favorite: false, hidden: false },
        ],
      );
    });
  });

  it("renders option_descriptors capability badges and driver-specific custom model placeholders", async () => {
    listProviderStatuses.mockResolvedValue([
      {
        ...CLAUDE_STATUS,
        models: [
          {
            slug: "sonnet",
            name: "Claude Sonnet",
            option_descriptors: [
              {
                type: "select",
                id: "reasoning_effort",
                label: "推理档位",
                role: "reasoning",
                options: [{ id: "high", label: "High" }],
              },
              {
                type: "boolean",
                id: "fast_mode",
                label: "快速模式",
              },
            ],
          },
        ],
      },
      {
        ...CLAUDE_STATUS,
        instance_id: "codex",
        driver: "codex",
        display_name: "Codex",
        models: [],
      },
    ]);
    listProviderInstances.mockResolvedValue([
      CLAUDE_INSTANCE,
      {
        instanceId: "codex",
        driver: "codex",
        displayName: "Codex",
        enabled: true,
      },
    ]);
    renderPage();
    await screen.findAllByText("Claude Code");

    expect(screen.getByText("推理档位")).toBeTruthy();
    expect(screen.getByText("快速模式")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /新增模型/ }));
    expect(
      (screen.getByLabelText("模型 Slug") as HTMLInputElement).placeholder,
    ).toBe("claude-sonnet-4-6");

    fireEvent.click(screen.getByRole("button", { name: /Codex/ }));
    fireEvent.click(screen.getByRole("button", { name: /新增模型/ }));
    expect(
      (screen.getByLabelText("模型 Slug") as HTMLInputElement).placeholder,
    ).toBe("gpt-5.4-custom");
  });
});
