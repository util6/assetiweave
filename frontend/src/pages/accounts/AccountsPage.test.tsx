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

import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { TooltipProvider } from "../../components/ui/tooltip";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { useAppUiStore } from "../../store/ui/appUiStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type {
  AccountUsageSource,
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { AccountsPage } from "./AccountsPage";

const listProviderStatuses = vi.fn();
const listProviderInstances = vi.fn();
const listProviderRuntimes = vi.fn();
const checkProviderRuntime = vi.fn();
const setProviderInstanceEnabled = vi.fn();
const updateProviderInstance = vi.fn();
const deleteProviderInstance = vi.fn();
const updateProviderInstanceModels = vi.fn();
const updateProviderInstanceRuntimeParams = vi.fn();
const updateProviderInstanceEnvVars = vi.fn();
const updateProviderInstanceModelPreferences = vi.fn();
const previewAccountImport = vi.fn();
const listAccountImportAdapters = vi.fn();
const applyAccountImport = vi.fn();
const listGatewayTemplates = vi.fn();
const createGatewayInstance = vi.fn();
const startOfficialOAuthLogin = vi.fn();
const listAccountUsageSources = vi.fn();
const refreshAccountUsageSources = vi.fn();
const refreshAccountUsageSource = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  listProviderStatuses: () => listProviderStatuses(),
  listProviderInstances: () => listProviderInstances(),
  listProviderRuntimes: () => listProviderRuntimes(),
  checkProviderRuntime: (id: string) => checkProviderRuntime(id),
  setProviderInstanceEnabled: (id: string, enabled: boolean) =>
    setProviderInstanceEnabled(id, enabled),
  updateProviderInstance: (input: unknown) => updateProviderInstance(input),
  deleteProviderInstance: (id: string) => deleteProviderInstance(id),
  updateProviderInstanceModels: (id: string, models: unknown) =>
    updateProviderInstanceModels(id, models),
  updateProviderInstanceRuntimeParams: (input: unknown) =>
    updateProviderInstanceRuntimeParams(input),
  updateProviderInstanceEnvVars: (id: string, vars: unknown) =>
    updateProviderInstanceEnvVars(id, vars),
  updateProviderInstanceModelPreferences: (id: string, prefs: unknown) =>
    updateProviderInstanceModelPreferences(id, prefs),
  listAccountImportAdapters: () => listAccountImportAdapters(),
  previewAccountImport: (adapterId: string, path?: string | null) =>
    previewAccountImport(adapterId, path),
  applyAccountImport: (
    adapterId: string,
    path?: string | null,
    selectedInstanceIds?: string[] | null,
    autoProbe?: boolean,
  ) => applyAccountImport(adapterId, path, selectedInstanceIds, autoProbe),
  listGatewayTemplates: () => listGatewayTemplates(),
  createGatewayInstance: (input: unknown) => createGatewayInstance(input),
  startOfficialOAuthLogin: (input: unknown) => startOfficialOAuthLogin(input),
  listAccountUsageSources: () => listAccountUsageSources(),
  refreshAccountUsageSources: () => refreshAccountUsageSources(),
  refreshAccountUsageSource: (id: string) => refreshAccountUsageSource(id),
  registerCustomProviderRuntime: vi.fn(),
  getAcpMarketCatalog: vi.fn(),
  refreshAcpMarketCatalog: vi.fn(),
  checkAcpMarketUpdates: vi.fn(),
  installAcpMarketRuntime: vi.fn(),
  upgradeAcpMarketRuntime: vi.fn(),
  uninstallProviderRuntime: vi.fn(),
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
  account_identifier: "dev@example.com",
  version: "1.2.3",
  capabilities: { probe_state: "confirmed" },
  models: [
    { slug: "sonnet", name: "Sonnet", is_default: true },
    { slug: "opus", name: "Opus" },
  ],
  checked_at: "2026-12-11T00:00:00Z",
};

const CLAUDE_NATIVE: ProviderInstanceView = {
  instanceId: "claude",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Code",
  enabled: true,
  storageLayout: "native_primary",
  envVars: [],
  modelPreferences: [],
};

const CLAUDE_WORK: ProviderInstanceView = {
  instanceId: "claude-work",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude 工作号",
  enabled: true,
  storageLayout: "auth_overlay",
  authMethod: "oauth",
  accountIdentifier: "work@example.com",
  accentColor: "#123456",
  roleNotes: "只跑重构",
  envVars: [{ name: "ANTHROPIC_API_KEY", value: "", sensitive: true, hasSecret: true }],
  modelPreferences: [],
};

const CLAUDE_WORK_USAGE: AccountUsageSource = {
  instance_id: "claude-work",
  driver: "claude",
  display_name: "Claude 工作号",
  quota_mode: "subscription_windows",
  refresh_policy: "auto_with_cooldown",
  windows: [
    {
      id: "five_hour",
      kind: "session",
      label: "5-hour",
      used_percent: 80,
      remaining_percent: 20,
      resets_at: "2026-12-12T12:00:00Z",
      window_duration_mins: 300,
    },
  ],
  balances: [],
  checked_at: "2026-12-12T09:00:00Z",
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  version: "1.2.3",
  launchArgs: [],
  updatedAt: "2026-12-11T00:00:00Z",
};

class StubResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function createTestQueryClient() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  queryClient.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: { ...defaultSettings },
  });
  return queryClient;
}

const onNavigateSubNav = vi.fn();

function renderPage(subNavId: "agent" | "web" = "agent") {
  const i18n = createAppI18nSync("zh");
  return render(
    <QueryClientProvider client={createTestQueryClient()}>
      <I18nProvider i18n={i18n}>
        <TooltipProvider delayDuration={0}>
          <div data-testid="accounts-page-host">
            <AccountsPage
              activeSubNavId={subNavId}
              onNavigateSubNav={onNavigateSubNav}
            />
          </div>
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", StubResizeObserver);
  Element.prototype.scrollIntoView = vi.fn();
  useNotificationStore.getState().clear();
  useAppUiStore.getState().clearAccountsRequestedTab();
  onNavigateSubNav.mockClear();
  listProviderStatuses.mockResolvedValue([CLAUDE_STATUS]);
  listProviderInstances.mockResolvedValue([CLAUDE_NATIVE, CLAUDE_WORK]);
  listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME]);
  checkProviderRuntime.mockResolvedValue({ id: "task-1" });
  setProviderInstanceEnabled.mockResolvedValue(CLAUDE_STATUS);
  updateProviderInstance.mockResolvedValue(CLAUDE_WORK);
  deleteProviderInstance.mockResolvedValue(undefined);
  updateProviderInstanceModels.mockResolvedValue(CLAUDE_STATUS);
  updateProviderInstanceRuntimeParams.mockResolvedValue({
    instance: CLAUDE_WORK,
    binaryPathExists: true,
  });
  updateProviderInstanceEnvVars.mockResolvedValue(CLAUDE_WORK);
  updateProviderInstanceModelPreferences.mockResolvedValue([]);
  listAccountImportAdapters.mockResolvedValue([
    {
      adapterId: "cockpit_tools",
      displayName: "Cockpit Tools",
      summary: "从本机已有的 Cockpit Tools 数据目录只读导入账号凭证",
      supportedDrivers: ["codex", "claude"],
      readOnly: true,
      quotaObservations: false,
      totpEntries: false,
      detected: true,
      root: "/tmp/cockpit",
      rootOrigin: "default_directory",
      detail: "Cockpit Tools 数据根（default_directory）",
    },
  ]);
  previewAccountImport.mockResolvedValue({
    adapterId: "cockpit_tools",
    items: [
      {
        instanceId: "acc_one",
        driver: "codex",
        sourceKind: "codex",
        displayName: "one@example.com",
        accountIdentifier: "one@example.com",
        region: null,
        planLabel: "plus",
        source: "codex:/tmp/accounts.json",
        status: "new",
        message: null,
      },
    ],
    unreadable: [],
    newCount: 1,
    refreshableCount: 0,
    alreadyUpToDateCount: 0,
    conflictCount: 0,
    root: "/tmp/cockpit",
    rootOrigin: "default_directory",
  });
  applyAccountImport.mockResolvedValue({
    imported: ["acc_one"],
    refreshed: [],
    probed: ["acc_one"],
    skipped: 0,
    failed: [],
  });
  listGatewayTemplates.mockResolvedValue([
    {
      id: "deepseek",
      label: "DeepSeek",
      description: "DeepSeek 官方 Anthropic 兼容端点。",
      hosts: ["claude"],
      baseUrl: "https://api.deepseek.com/anthropic",
      defaultModels: ["deepseek-v4-pro"],
      quotaProtocol: "http_balance",
      wireApi: "anthropic_messages",
      authEnvKey: "ANTHROPIC_AUTH_TOKEN",
    },
  ]);
  createGatewayInstance.mockResolvedValue(CLAUDE_WORK);
  startOfficialOAuthLogin.mockResolvedValue({ id: "task-oauth" });
  listAccountUsageSources.mockResolvedValue([CLAUDE_WORK_USAGE]);
  refreshAccountUsageSources.mockResolvedValue({ id: "task-quota-auto" });
  refreshAccountUsageSource.mockResolvedValue({ id: "task-quota-manual" });
});

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

describe("accounts workspace", () => {
  it("groups accounts by engine, pins the native slot first and renders the compact quota indicator", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");

    const list = screen.getByLabelText("账号列表");
    const rows = within(list).getAllByRole("button");
    expect(rows[0]?.textContent).toContain("Claude Code");
    expect(rows[0]?.textContent).toContain("本机默认");
    expect(rows[1]?.textContent).toContain("Claude 工作号");

    // 账号邮箱/端点标识 + 认证类型徽章 + 强调色点 + 紧凑配额指示（工单 419 接入）。
    expect(within(list).getByText("work@example.com")).toBeTruthy();
    expect(within(list).getAllByText("oauth").length).toBeGreaterThanOrEqual(1);
    await waitFor(() => {
      expect(list.querySelectorAll("[data-account-quota=\"window\"]").length).toBe(1);
    });
    // 没有配额快照的账号如实显示「按量计费」，绝不渲染占位假数字。
    expect(list.querySelectorAll("[data-account-quota=\"none\"]").length).toBe(1);
    expect(within(list).getByText("20%")).toBeTruthy();
  });

  it("filters accounts down to a single flagship brand", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");

    fireEvent.click(screen.getByRole("button", { name: /^Codex/ }));
    expect(screen.queryByText("Claude 工作号")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /^Claude Code/ }));
    expect(await screen.findByText("Claude 工作号")).toBeTruthy();
  });

  it("edits display name, accent colour and role notes through the account-asset patch", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /Claude 工作号/ }));

    fireEvent.change(screen.getByLabelText("账号显示名"), {
      target: { value: "Claude 重构号" },
    });
    fireEvent.change(screen.getByLabelText("职责与成本备注"), {
      target: { value: "只跑重构，预算走团队池" },
    });
    fireEvent.click(screen.getByRole("button", { name: /保存账号资产/ }));

    await waitFor(() => {
      expect(updateProviderInstance).toHaveBeenCalledWith({
        instanceId: "claude-work",
        displayName: "Claude 重构号",
        accentColor: "#123456",
        roleNotes: "只跑重构，预算走团队池",
      });
    });
    expect(
      useNotificationStore
        .getState()
        .notifications.some((item) => item.tone === "success"),
    ).toBe(true);
  });

  it("probes a single account through the instance-scoped command", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /Claude 工作号/ }));
    fireEvent.click(screen.getByRole("button", { name: /单账号探活/ }));

    await waitFor(() => {
      expect(checkProviderRuntime).toHaveBeenCalledWith("claude-work");
    });
  });

  it("saves sensitive env vars without ever sending the stored plaintext", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /Claude 工作号/ }));

    fireEvent.click(screen.getByRole("button", { name: /保存环境变量/ }));
    await waitFor(() => {
      expect(updateProviderInstanceEnvVars).toHaveBeenCalledWith("claude-work", [
        { name: "ANTHROPIC_API_KEY", value: "", sensitive: true },
      ]);
    });
  });

  it("refuses to delete the native slot and deletes a managed account after confirmation", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    const list = screen.getByLabelText("账号列表");

    fireEvent.click(within(list).getByRole("button", { name: /Claude Code/ }));
    expect(
      (screen.getByRole("button", { name: /删除受管账号/ }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);

    fireEvent.click(
      within(list).getByRole("button", { name: /Claude 工作号/ }),
    );
    fireEvent.click(screen.getByRole("button", { name: /删除受管账号/ }));
    fireEvent.click(await screen.findByRole("button", { name: /确认删除/ }));

    await waitFor(() => {
      expect(deleteProviderInstance).toHaveBeenCalledWith("claude-work");
    });
  });

  it("routes failures to the global notification station instead of an inline banner", async () => {
    updateProviderInstance.mockRejectedValueOnce(new Error("控制面写入失败"));
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /Claude 工作号/ }));

    fireEvent.change(screen.getByLabelText("账号显示名"), {
      target: { value: "改名失败" },
    });
    fireEvent.click(screen.getByRole("button", { name: /保存账号资产/ }));

    await waitFor(() => {
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (item) => item.tone === "error" && item.message === "控制面写入失败",
          ),
      ).toBe(true);
    });
    const pageHost = screen.getByTestId("accounts-page-host");
    expect(within(pageHost).queryByText("控制面写入失败")).toBeNull();
  });

  it("honours a deep link that filters to a brand and focuses an instance", async () => {
    useAppUiStore
      .getState()
      .requestAccountsTab("agent", { brand: "claude", instanceId: "claude-work" });
    renderPage();

    await screen.findAllByText("Claude 工作号");
    expect(
      (screen.getByLabelText("账号显示名") as HTMLInputElement).value,
    ).toBe("Claude 工作号");
  });

  it("renders the web accounts sub page selected by the top sub navigation", async () => {
    renderPage("web");
    expect(await screen.findByText(/网页同步账号属于主库账号域/)).toBeTruthy();
    // 顶部 SubNavigation 接管两视图后，页面内不得再出现第二排视图切换栏。
    const pageHost = screen.getByTestId("accounts-page-host");
    expect(
      within(pageHost).queryByRole("button", { name: /网页同步账号/ }),
    ).toBeNull();
    expect(
      within(pageHost).queryByRole("button", { name: /Agent 账号与凭证/ }),
    ).toBeNull();
  });

  it("routes a requested deep-link segment to the matching sub page", async () => {
    renderPage("agent");
    await screen.findByText("Claude 工作号");

    act(() => {
      useAppUiStore.getState().requestAccountsTab("web");
    });

    await waitFor(() => {
      expect(onNavigateSubNav).toHaveBeenCalledWith("web");
    });
    expect(useAppUiStore.getState().accountsRequestedTab).toBeNull();
  });

  it("previews an external import read-only and applies the selected accounts", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /外部导入/ }));

    expect(
      await screen.findByRole("heading", { name: "从外部账号库导入" }),
    ).toBeTruthy();

    // Step 1 is always shown first: the user picks the source explicitly.
    expect(await screen.findByText("Cockpit Tools")).toBeTruthy();
    expect(previewAccountImport).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: /Cockpit Tools/ }));

    await waitFor(() => {
      expect(previewAccountImport).toHaveBeenCalledWith("cockpit_tools", null);
    });
    expect(await screen.findByText("one@example.com")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /导入 1 个账号/ }));
    await waitFor(() => {
      expect(applyAccountImport).toHaveBeenCalledWith(
        "cockpit_tools",
        null,
        ["acc_one"],
        false,
      );
    });
    expect(
      useNotificationStore
        .getState()
        .notifications.some((item) => item.tone === "success"),
    ).toBe(true);
  });

  it("creates a gateway account from a template without ever echoing the key back", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /添加账号/ }));

    expect(
      await screen.findByRole("heading", { name: "添加账号" }),
    ).toBeTruthy();
    fireEvent.change(screen.getByPlaceholderText("glm-work"), {
      target: { value: "ds-work" },
    });
    fireEvent.change(screen.getByPlaceholderText("GLM 编程套餐"), {
      target: { value: "DeepSeek 工作号" },
    });
    const keyInput = document.querySelector('input[type="password"]');
    fireEvent.change(keyInput as HTMLInputElement, {
      target: { value: "sk-live" },
    });
    fireEvent.click(screen.getByRole("button", { name: /创建账号/ }));

    await waitFor(() => {
      expect(createGatewayInstance).toHaveBeenCalledWith(
        expect.objectContaining({
          templateId: "deepseek",
          host: "claude",
          instanceId: "ds-work",
          apiKey: "sk-live",
        }),
      );
    });
  });

  it("starts an official OAuth isolated login as a background task", async () => {
    renderPage();
    await screen.findByText("Claude 工作号");
    fireEvent.click(screen.getByRole("button", { name: /添加账号/ }));

    expect(
      await screen.findByRole("heading", { name: "添加账号" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "官方 OAuth 隔离登录" }));
    fireEvent.change(screen.getByPlaceholderText("glm-work"), {
      target: { value: "claude-oauth" },
    });
    fireEvent.click(screen.getByRole("button", { name: /开始官方登录/ }));

    await waitFor(() => {
      expect(startOfficialOAuthLogin).toHaveBeenCalledWith(
        expect.objectContaining({
          instanceId: "claude-oauth",
          driver: "claude",
        }),
      );
    });
    expect(
      useNotificationStore
        .getState()
        .notifications.some((item) => item.tone === "success"),
    ).toBe(true);
  });

  it("isolates the local list scroll from the primary detail scroll that drives header collapse", async () => {
    const { container } = renderPage();
    await screen.findByText("Claude 工作号");

    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    expect(container.querySelector("[data-workspace-toolbar]")).toBeTruthy();

    const header = container.querySelector<HTMLElement>("[data-collapsed]");
    const primaries = container.querySelectorAll<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    const locals = container.querySelectorAll<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    expect(primaries).toHaveLength(1);
    expect(locals).toHaveLength(1);
    expect(header?.getAttribute("data-collapsed")).toBe("false");

    act(() => {
      locals[0]!.scrollTop = 300;
      fireEvent.scroll(locals[0]!, { target: { scrollTop: 300 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("false");

    act(() => {
      primaries[0]!.scrollTop = 400;
      fireEvent.scroll(primaries[0]!, { target: { scrollTop: 400 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("true");
  });
});
