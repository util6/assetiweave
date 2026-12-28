// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "../../components/ui/tooltip";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { AiProvidersPage } from "./AiProvidersPage";

const getAcpMarketCatalogMock = vi.hoisted(() => vi.fn());
const checkProviderRuntime = vi.fn<(...args: unknown[]) => Promise<unknown>>(
  async () => ({
    id: "task-probe-1",
    kind: "provider_probe",
    status: "running",
    stages: [],
    metadata: { action: "probe", instanceId: "opencode" },
  }),
);

vi.mock("../../services/agentProviders", () => ({
  listProviderStatuses: async () => [
    {
      instance_id: "opencode",
      driver: "generic_acp",
      display_name: "OpenCode",
      enabled: true,
      installed: true,
      available: true,
      connected: true,
      state: "ready",
      auth_status: "authenticated",
      version: "1.2.3",
      probed_version: "1.2.3",
      capabilities: {
        probe_state: "confirmed",
        supports_streaming: true,
        supports_ephemeral_session: true,
        supports_native_session_delete: true,
      },
      models: [],
      checked_at: "2026-12-25T00:00:00Z",
    },
    {
      instance_id: "openai-direct",
      driver: "direct_http",
      display_name: "OpenAI Direct",
      enabled: true,
      installed: true,
      available: true,
      connected: true,
      state: "ready",
      auth_status: "authenticated",
      version: null,
      capabilities: {
        probe_state: "confirmed",
        supports_stateless_inference: true,
      },
      models: [],
      checked_at: "2026-12-25T00:00:00Z",
    },
  ],
  listProviderInstances: async () => [
    {
      instanceId: "opencode",
      driver: "generic_acp",
      runtimeDriver: "opencode",
      displayName: "OpenCode",
      enabled: true,
      storageLayout: "native_primary",
      envVars: [],
      modelPreferences: [],
      isDefaultForDriver: true,
    },
    {
      instanceId: "openai-direct",
      driver: "direct_http",
      runtimeDriver: "direct_http",
      displayName: "OpenAI Direct",
      enabled: true,
      storageLayout: "native_primary",
      envVars: [],
      modelPreferences: [],
      driverConfig: {
        base_url: "https://api.openai.com/v1",
        wire_api: "openai_chat",
      },
    },
  ],
  listProviderRuntimes: async () => [
    {
      driver: "opencode",
      source: "system_path",
      form: "binary_archive",
      binaryPath: "/opt/homebrew/bin/opencode",
      managedDir: null,
      version: "1.2.3",
      launchArgs: ["acp"],
    },
    {
      driver: "my-local-acp",
      source: "system_path",
      form: "custom_command",
      binaryPath: "/usr/local/bin/my-local-acp",
      managedDir: null,
      version: null,
      launchArgs: ["--acp"],
    },
  ],
  getAcpMarketCatalog: () => getAcpMarketCatalogMock(),
  listAccountUsageSources: async () => [],
  refreshAccountUsageSources: async () => ({ id: "task-quota-auto" }),
  checkProviderRuntime: (...args: unknown[]) => checkProviderRuntime(...args),
  registerCustomProviderRuntime: vi.fn(),
  refreshAcpMarketCatalog: vi.fn(),
  checkAcpMarketUpdates: vi.fn(),
  installAcpMarketRuntime: vi.fn(),
  upgradeAcpMarketRuntime: vi.fn(),
  uninstallProviderRuntime: vi.fn(),
  setProviderInstanceEnabled: vi.fn(),
  updateProviderInstance: vi.fn(),
  deleteProviderInstance: vi.fn(),
  updateProviderInstanceModels: vi.fn(),
  updateProviderInstanceRuntimeParams: vi.fn(),
  updateProviderInstanceEnvVars: vi.fn(),
  updateProviderInstanceModelPreferences: vi.fn(),
  verifyProviderInstanceModel: vi.fn(),
  refreshAccountUsageSource: vi.fn(),
  listGatewayTemplates: async () => [],
  createGatewayInstance: vi.fn(),
  createDirectHttpInstance: vi.fn(),
  startOfficialOAuthLogin: vi.fn(),
  listAccountImportAdapters: async () => [],
  previewAccountImport: vi.fn(),
  applyAccountImport: vi.fn(),
}));

const DEFAULT_MARKET_CATALOG = {
  source: "builtin_fallback",
  offline: true,
  fetchedAt: null,
  cachedAt: null,
  notice: null,
  entries: [
    {
      id: "opencode",
      name: "OpenCode",
      description: "OpenCode ACP engine",
      version: "1.2.3",
      localVersion: "1.2.3",
      installed: true,
      managed: false,
      installedForm: "binary_archive",
      catalogTier: "first_class",
      builtinDriver: "opencode",
      managedInstallSupported: true,
      enabledInstances: 1,
      repositoryUrl: null,
      websiteUrl: null,
      installGuideUrl: null,
      license: null,
      licenseUrl: null,
      authors: [],
      distributions: [
        {
          kind: "binary_archive",
          platformMatched: true,
          command: "opencode",
          package: null,
          args: ["acp"],
          hasSha256: true,
          availablePlatforms: ["darwin-aarch64"],
        },
      ],
      update: { state: "upToDate" },
    },
    {
      id: "gemini",
      name: "Gemini CLI",
      description: "Official Gemini ACP registry agent",
      version: "0.9.0",
      localVersion: null,
      installed: false,
      managed: false,
      installedForm: null,
      catalogTier: "registry",
      builtinDriver: null,
      managedInstallSupported: true,
      enabledInstances: 0,
      repositoryUrl: null,
      websiteUrl: null,
      installGuideUrl: null,
      license: null,
      licenseUrl: null,
      authors: [],
      distributions: [
        {
          kind: "npx",
          platformMatched: true,
          command: null,
          package: "@google/gemini-cli",
          args: ["--acp"],
          hasSha256: false,
          availablePlatforms: ["darwin-aarch64"],
        },
      ],
      update: null,
    },
  ],
};

function renderPage(activeSubNavId = "acp", onNavigateSubNav = vi.fn()) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  const ui = (subNavId: string) => (
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <TooltipProvider>
          <AiProvidersPage
            activeSubNavId={subNavId}
            onNavigateSubNav={onNavigateSubNav}
          />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>
  );
  const rendered = render(ui(activeSubNavId));
  return {
    onNavigateSubNav,
    switchSubNav: (next: string) => rendered.rerender(ui(next)),
    ...rendered,
  };
}

describe("AiProvidersPage (工单 532)", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.hasAttribute("data-render-safe-scroll-surface") ? 560 : 0;
      },
    });
    Object.defineProperty(HTMLElement.prototype, "scrollHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.hasAttribute("data-render-safe-scroll-surface") ? 1800 : 0;
      },
    });
    resetWorkspaceUiStores();
    checkProviderRuntime.mockClear();
    getAcpMarketCatalogMock
      .mockReset()
      .mockResolvedValue(DEFAULT_MARKET_CATALOG);
  });

  afterEach(() => {
    cleanup();
    resetWorkspaceUiStores();
    vi.unstubAllGlobals();
  });

  it("merges installed ledger and ACP market, defaulting to installed engines and excluding direct_http", async () => {
    const { onNavigateSubNav } = renderPage("acp");

    await waitFor(() => {
      expect(screen.getByText("本机运行时台账")).toBeTruthy();
    });
    expect(screen.getByText("协议能力")).toBeTruthy();
    expect(screen.queryByText("OpenAI Direct")).toBeNull();
    expect(screen.queryByText("Gemini CLI")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "立即探活" }));
    await waitFor(() => {
      expect(checkProviderRuntime).toHaveBeenCalledWith("opencode");
    });

    fireEvent.click(
      screen.getByRole("button", { name: "在「账号凭证」中查看该引擎" }),
    );
    expect(onNavigateSubNav).toHaveBeenCalledWith("accounts");

    // 切换至全部市场可见未安装的官方注册表条目，详情头不再重复渲染 ID 徽章。
    const statusTrigger = screen.getByRole("button", { name: "安装状态筛选" });
    fireEvent.pointerDown(statusTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.click(await screen.findByRole("menuitem", { name: /全部市场/ }));
    expect(await screen.findByText("Gemini CLI")).toBeTruthy();
    fireEvent.click(screen.getByText("Gemini CLI"));
    expect(screen.queryByText("协议能力")).toBeNull();
    expect(screen.queryByText("gemini")).toBeNull();
    expect(screen.getByRole("button", { name: /安装（npx）/ })).toBeTruthy();

    // 搜索框（DebouncedToolbarSearch）仍可按机器 ID 命中条目。
    const searchInput = screen.getByLabelText("搜索 ACP 引擎或市场条目");
    fireEvent.change(searchInput, { target: { value: "gemini" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });
    await waitFor(() => {
      expect(screen.getAllByText("Gemini CLI").length).toBeGreaterThan(0);
    });
    fireEvent.change(searchInput, { target: { value: "" } });
    fireEvent.keyDown(searchInput, { key: "Enter" });

    // 切换至自定义命令筛选可见手动登记条目，并验证「可更新」已并入同一状态下拉。
    fireEvent.pointerDown(statusTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    expect(
      await screen.findByRole("menuitem", { name: /可更新 \(0\)/ }),
    ).toBeTruthy();
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /自定义命令/ }),
    );
    expect((await screen.findAllByText("my-local-acp")).length).toBeGreaterThan(
      0,
    );
  });

  it("hosts PageMetrics and offline snapshot badge inside collapsible PageHeader so capsules collapse together on scroll", async () => {
    const { container } = renderPage("acp");
    await waitFor(() => {
      expect(screen.getByText("本机运行时台账")).toBeTruthy();
    });

    const collapsibleHeader =
      container.querySelector<HTMLElement>("[data-collapsed]");
    const toolbarSlot = container.querySelector<HTMLElement>(
      "[data-workspace-toolbar]",
    );
    expect(collapsibleHeader?.querySelector("[data-page-metric]")).toBeTruthy();
    expect(collapsibleHeader?.textContent).toContain("离线内置快照");
    expect(toolbarSlot?.querySelector("[data-page-metric]")).toBeNull();
    expect(toolbarSlot?.textContent).not.toContain("离线内置快照");
    expect(toolbarSlot?.textContent).not.toContain("缓存时间");

    const primary = container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(primary).toBeTruthy();
    expect(collapsibleHeader?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      primary!.scrollTop = 420;
      fireEvent.scroll(primary!, { target: { scrollTop: 420 } });
    });
    expect(collapsibleHeader?.getAttribute("data-collapsed")).toBe("true");
  });

  it("keeps skeleton visible while any ACP query is still loading (OR semantics)", async () => {
    getAcpMarketCatalogMock.mockImplementationOnce(() => new Promise(() => {}));
    const { container } = renderPage("acp");

    await waitFor(() => {
      expect(container.querySelector(".ui-skeleton")).toBeTruthy();
    });
    expect(screen.queryByText("没有匹配的 ACP 条目")).toBeNull();
  });

  it("preserves ACP filter state when switching to API/Accounts and back", async () => {
    const { switchSubNav } = renderPage("acp");
    await waitFor(() => {
      expect(screen.getByText("本机运行时台账")).toBeTruthy();
    });

    fireEvent.pointerDown(
      screen.getByRole("button", { name: "安装状态筛选" }),
      { button: 0, ctrlKey: false, clientX: 200, clientY: 200 },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: /全部市场/ }));
    expect(await screen.findByText("Gemini CLI")).toBeTruthy();

    switchSubNav("api");
    expect(await screen.findByText("OpenAI Direct")).toBeTruthy();

    switchSubNav("acp");
    expect(await screen.findByText("Gemini CLI")).toBeTruthy();
  });

  it("shows only direct_http endpoints in API sub-page with add button in toolbar and opens modal", async () => {
    const { container } = renderPage("api");

    expect(await screen.findByText("OpenAI Direct")).toBeTruthy();
    expect(screen.queryByText("OpenCode")).toBeNull();

    const toolbarSlot = container.querySelector<HTMLElement>(
      "[data-workspace-toolbar]",
    );
    const addButton = screen.getByRole("button", { name: "添加 API 端点" });
    expect(toolbarSlot?.contains(addButton)).toBe(true);

    fireEvent.click(addButton);
    expect(
      await screen.findByRole("heading", { name: "添加 API 端点" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("tab", { name: "Coding Plan / 网关" }),
    ).toBeNull();
  });

  it("excludes direct_http from accounts sub-page, places add/import in toolbar, and links back to ACP engines", async () => {
    const { container, onNavigateSubNav } = renderPage("accounts");

    expect((await screen.findAllByText("OpenCode")).length).toBeGreaterThan(0);
    expect(screen.queryByText("OpenAI Direct")).toBeNull();

    const toolbarSlot = container.querySelector<HTMLElement>(
      "[data-workspace-toolbar]",
    );
    expect(
      toolbarSlot?.contains(screen.getByRole("button", { name: "添加账号" })),
    ).toBe(true);
    expect(
      toolbarSlot?.contains(screen.getByRole("button", { name: "外部导入" })),
    ).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "ACP 引擎" }));
    expect(onNavigateSubNav).toHaveBeenCalledWith("acp");
  });
});
