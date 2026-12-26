// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AiBusinessBindingsView } from "./AiBusinessBindingsView";
import { aiBusinessBindingsKey } from "../../../store/settings/aiBindings";
import { defaultSettings } from "../../../store/settings/settingsSchema";
import type {
  AiBindingCandidateView,
  AiBusinessBindingsView as BindingsView,
} from "../../../store/settings/aiBindings";

const updateSettingMock = vi.hoisted(() => vi.fn());
const checkProviderRuntimeMock = vi.hoisted(() => vi.fn());
const verifyProviderInstanceModelMock = vi.hoisted(() => vi.fn());
const settingsState = vi.hoisted(() => ({ current: null as unknown }));
const notifyMock = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  info: vi.fn(),
  warning: vi.fn(),
}));

vi.mock("../../../store/notifications/notificationStore", () => ({
  notify: notifyMock,
}));

vi.mock("../../../store/settings/useAppSettings", () => ({
  useAppSettings: () => ({
    resetSettings: vi.fn(),
    retrySave: vi.fn(),
    setColumnLayout: vi.fn(),
    setColumnLayoutAsync: vi.fn(),
    settings: settingsState.current ?? defaultSettings,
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
}));

vi.mock("../../../services/agentProviders", () => ({
  checkProviderRuntime: (instanceId: string) =>
    checkProviderRuntimeMock(instanceId),
  verifyProviderInstanceModel: (instanceId: string, model?: string | null) =>
    verifyProviderInstanceModelMock(instanceId, model),
}));

function candidate(
  overrides: Partial<AiBindingCandidateView> = {},
): AiBindingCandidateView {
  return {
    instanceId: "opencode",
    displayName: "OpenCode",
    driver: "opencode",
    driverLabel: "OpenCode",
    accountIdentifier: "opencode@example.com",
    storageLayout: "auth_overlay",
    planLabel: null,
    isDefaultForDriver: false,
    quotaSummary: null,
    enabled: true,
    available: true,
    connected: true,
    probeState: "confirmed",
    selectable: true,
    missingCapabilities: [],
    unconfirmed: false,
    supportsEphemeralSession: true,
    supportsNativeSessionDelete: true,
    models: [],
    defaultModel: null,
    ...overrides,
  };
}

function noHidden() {
  return {
    total: 0,
    disabled: 0,
    unavailable: 0,
    disconnected: 0,
    unconfirmed: 0,
    capabilityMissing: 0,
  };
}

function view(): BindingsView {
  return {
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
        hiddenCandidates: {
          total: 2,
          disabled: 0,
          unavailable: 0,
          disconnected: 0,
          unconfirmed: 1,
          capabilityMissing: 1,
        },
        candidates: [
          candidate({
            models: [
              { slug: "opencode/hy3", name: "Hy3", isDefault: true },
              { slug: "opencode/other", name: "Other", isDefault: false },
            ],
            defaultModel: "opencode/hy3",
            isDefaultForDriver: true,
            planLabel: "Pro 订阅",
            quotaSummary: {
              label: "5 小时窗口",
              kind: "session",
              usedPercent: 82,
              remainingPercent: 18,
            },
          }),
          candidate({
            instanceId: "antigravity",
            displayName: "Antigravity",
            driver: "antigravity",
            driverLabel: "Antigravity",
            accountIdentifier: null,
            selectable: false,
            missingCapabilities: ["ephemeral_session"],
          }),
          candidate({
            instanceId: "never-probed",
            displayName: "Never Probed",
            driver: "codex",
            driverLabel: "Codex",
            accountIdentifier: null,
            probeState: "unprobed",
            selectable: false,
            unconfirmed: true,
          }),
        ],
      },
      {
        slot: "prompt.optimization",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: "gone",
        modelId: null,
        repairReason: "instance_missing",
        missingCapabilities: [],
        message: "绑定的运行时实例已不存在（已卸载或已改名），请重新指定",
        hiddenCandidates: noHidden(),
        candidates: [],
      },
      {
        slot: "memory.cognition",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["text_generation", "ephemeral_session"],
        providerInstanceId: null,
        modelId: null,
        repairReason: "unbound",
        missingCapabilities: [],
        message: "尚未绑定运行时实例",
        hiddenCandidates: noHidden(),
        candidates: [],
      },
      {
        slot: "memory.recall",
        workloadClass: "stateful_tool_session",
        requiredCapabilities: ["agent_session", "native_resume", "mcp_tools"],
        providerInstanceId: "opencode",
        modelId: "opencode/other",
        repairReason: null,
        missingCapabilities: [],
        message: null,
        hiddenCandidates: noHidden(),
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
        hiddenCandidates: noHidden(),
        candidates: [],
      },
    ],
  };
}

function renderView(
  focusSlot: Parameters<typeof AiBusinessBindingsView>[0] = {},
  data: BindingsView = view(),
) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  queryClient.setQueryData(aiBusinessBindingsKey, data);
  return render(
    <QueryClientProvider client={queryClient}>
      <AiBusinessBindingsView {...focusSlot} />
    </QueryClientProvider>,
  );
}

describe("AiBusinessBindingsView", () => {
  beforeEach(() => {
    settingsState.current = defaultSettings;
    updateSettingMock.mockReset();
    notifyMock.success.mockReset();
    notifyMock.error.mockReset();
    checkProviderRuntimeMock.mockReset().mockResolvedValue({ id: "task-1" });
    verifyProviderInstanceModelMock
      .mockReset()
      .mockResolvedValue({ id: "verify-1" });
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    Element.prototype.scrollIntoView = vi.fn();
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("renders all five slots grouped by workload class with required capability pills", async () => {
    renderView();

    expect(await screen.findByText("对话卡片翻译")).toBeTruthy();
    expect(screen.getByText("提示词优化")).toBeTruthy();
    expect(screen.getByText("记忆认知提炼")).toBeTruthy();
    expect(screen.getByText("记忆深度召回")).toBeTruthy();
    expect(screen.getByText("外部工具调用")).toBeTruthy();

    // 分组标题与槽位的分类徽章同文案，因此按出现次数断言。
    expect(screen.getAllByText("无状态一次性任务").length).toBeGreaterThan(1);
    expect(
      screen.getAllByText("带工具的有状态会话任务").length,
    ).toBeGreaterThan(0);
    expect(screen.getAllByText("无痕单次执行").length).toBeGreaterThan(0);
    expect(screen.getAllByText("宿主 MCP 挂载").length).toBeGreaterThan(0);
  });

  it("hard-filters the account dropdown down to the net list", async () => {
    renderView();

    const trigger = await screen.findByLabelText("对话卡片翻译 运行时实例");
    trigger.click();

    // 净列表：可选账号连同品牌徽章、账号标识、默认标记、订阅标签与紧凑余量一起出现。
    // 触发器与下拉项都会渲染同一份元信息，因此按「至少出现一次」断言。
    expect((await screen.findAllByText("OpenCode")).length).toBeGreaterThan(0);
    expect(screen.getAllByText("opencode@example.com").length).toBeGreaterThan(
      0,
    );
    expect(screen.getAllByText("默认账号").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Pro 订阅").length).toBeGreaterThan(0);
    expect(screen.getAllByText("5 小时窗口 余 18%").length).toBeGreaterThan(0);

    // 被过滤的账号一律不渲染 —— 不塞灰项。
    expect(screen.queryByText("Antigravity")).toBeNull();
    expect(screen.queryByText("Never Probed")).toBeNull();
    expect(screen.queryByText("实测不支持：无痕单次执行")).toBeNull();
    expect(screen.queryByText("尚未探活确认能力")).toBeNull();
  });

  it("names the hidden account count and deep-links to the accounts workspace", async () => {
    const onOpenAccount = vi.fn();
    renderView({ onOpenAccount });

    // 归因必须按后端实际分桶渲染：这里只有「未探活」与「能力不满足」两桶非空。
    expect(
      await screen.findByText(/已隐藏 2 个账号（未探活 \/ 能力不满足）/),
    ).toBeTruthy();

    const link = screen.getByRole("button", { name: "前往「账号」探活" });
    link.click();

    // 深链不带实例定位：目标是「账号」工作区的探活入口。
    expect(onOpenAccount).toHaveBeenCalledWith(null);
  });

  it("attributes a hidden unavailable account instead of dropping the bucket", async () => {
    const data = view();
    data.slots[0].hiddenCandidates = {
      total: 2,
      disabled: 0,
      unavailable: 1,
      disconnected: 0,
      unconfirmed: 0,
      capabilityMissing: 1,
    };
    renderView({}, data);

    // 「未安装或未就绪」是后端 `unavailable` 桶的归因，绝不能从提示里消失。
    expect(
      await screen.findByText(
        /已隐藏 2 个账号（未安装或未就绪 \/ 能力不满足）/,
      ),
    ).toBeTruthy();
    // 数量为空桶不得凭空虚报归因。
    expect(screen.queryByText(/已隐藏 2 个账号（未探活/)).toBeNull();
  });

  it("triggers a verification only when the user clicks 测试当前绑定", async () => {
    renderView();

    expect(verifyProviderInstanceModelMock).not.toHaveBeenCalled();

    const buttons = await screen.findAllByRole("button", {
      name: /测试当前绑定/,
    });
    buttons[0].click();

    await waitFor(() =>
      expect(verifyProviderInstanceModelMock).toHaveBeenCalledWith(
        "opencode",
        null,
      ),
    );
  });

  it("isolates verification busy state per slot when two slots share an account", async () => {
    let resolveVerify!: (value: {
      id: string;
      kind: string;
      state: string;
    }) => void;
    verifyProviderInstanceModelMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveVerify = resolve;
        }),
    );
    const shared = view();
    shared.slots[3].candidates = [candidate({ instanceId: "opencode" })];
    renderView({}, shared);

    const buttons = await screen.findAllByRole("button", {
      name: /测试当前绑定/,
    });
    expect(buttons).toHaveLength(2);
    buttons[0].click();

    await waitFor(() => {
      expect((buttons[0] as HTMLButtonElement).disabled).toBe(true);
      expect(screen.getAllByText("后台实测进行中…")).toHaveLength(1);
    });
    expect((buttons[1] as HTMLButtonElement).disabled).toBe(false);

    resolveVerify({
      id: "verify-shared-1",
      kind: "providerops",
      state: "running",
    });

    await waitFor(() => {
      expect(verifyProviderInstanceModelMock).toHaveBeenCalledWith(
        "opencode",
        null,
      );
      expect((buttons[0] as HTMLButtonElement).disabled).toBe(true);
      expect(screen.getAllByText("后台实测进行中…")).toHaveLength(1);
    });
    expect((buttons[1] as HTMLButtonElement).disabled).toBe(false);
  });

  it("warns up front when the engine leaves a native trace", async () => {
    const traceless = view();
    traceless.slots[0].candidates[0] = candidate({
      supportsEphemeralSession: false,
      supportsNativeSessionDelete: false,
    });
    renderView({}, traceless);

    expect(
      await screen.findByText(
        /将发起一次轻量实测，可能在该工具原生历史中留存 1 条极短测试记录/,
      ),
    ).toBeTruthy();
  });

  it("stays quiet for an engine that declares traceless execution", async () => {
    renderView();

    await screen.findByText("对话卡片翻译");
    expect(
      screen.queryByText(
        /将发起一次轻量实测，可能在该工具原生历史中留存 1 条极短测试记录/,
      ),
    ).toBeNull();
  });

  it("surfaces 绑定需修复 instead of silently substituting another instance", async () => {
    renderView();

    await waitFor(() =>
      expect(screen.getAllByText(/绑定需修复/).length).toBeGreaterThan(0),
    );
    expect(screen.getByText(/绑定的运行时实例已不存在/)).toBeTruthy();
    // 视图自身绝不写绑定：只有用户显式选择才会写。
    expect(updateSettingMock).not.toHaveBeenCalled();
  });

  it("offers a one-click re-probe for the bound instance", async () => {
    renderView();

    const reprobeButtons = await screen.findAllByRole("button", {
      name: /重新探活/,
    });
    reprobeButtons[0].click();

    await waitFor(() =>
      expect(checkProviderRuntimeMock).toHaveBeenCalledWith("opencode"),
    );
  });

  it("submits the background re-probe silently", async () => {
    renderView();

    const reprobeButtons = await screen.findAllByRole("button", {
      name: /重新探活/,
    });
    reprobeButtons[0].click();

    await waitFor(() =>
      expect(checkProviderRuntimeMock).toHaveBeenCalledWith("opencode"),
    );
    // 后台长任务静默提交：进行中状态由按钮忙碌态与任务中心承担，绝不弹「已发起」。
    expect(notifyMock.success).not.toHaveBeenCalled();
  });

  it("still reports a rejected background submit", async () => {
    checkProviderRuntimeMock.mockRejectedValue(new Error("探活提交失败"));
    renderView();

    const reprobeButtons = await screen.findAllByRole("button", {
      name: /重新探活/,
    });
    reprobeButtons[0].click();

    await waitFor(() =>
      expect(notifyMock.error).toHaveBeenCalledWith("探活提交失败", {
        dedupeKey: "ai-bindings-reprobe-error",
      }),
    );
    expect(notifyMock.success).not.toHaveBeenCalled();
  });

  it("writes only the changed slot when the user picks a model", async () => {
    renderView();

    const trigger = await screen.findByLabelText("对话卡片翻译 目标模型");
    trigger.click();
    const option = await screen.findByText("Other");
    option.click();

    await waitFor(() =>
      expect(updateSettingMock).toHaveBeenCalledWith("aiBusinessBindings", {
        ...defaultSettings.aiBusinessBindings,
        "translation.card": {
          providerInstanceId: "",
          modelId: "opencode/other",
        },
      }),
    );
  });

  it("renders a cards skeleton while bindings query is loading", () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const { container } = render(
      <QueryClientProvider client={queryClient}>
        <AiBusinessBindingsView />
      </QueryClientProvider>,
    );
    expect(container.querySelector(".ui-skeleton")).toBeTruthy();
    expect(screen.queryByText("当前没有可展示的业务槽位。")).toBeNull();
  });

  it("consumes focusSlot after scrolling so deep-link highlight does not leak", async () => {
    const onFocusSlotConsumed = vi.fn();
    renderView({ focusSlot: "translation.card", onFocusSlotConsumed });

    await screen.findByText("对话卡片翻译");
    expect(onFocusSlotConsumed).toHaveBeenCalledTimes(1);
  });

  it("surfaces external switch and channel notices on affected slots", async () => {
    settingsState.current = {
      ...defaultSettings,
      memory: {
        ...defaultSettings.memory,
        generationEnabled: false,
      },
      conversationTranslation: {
        ...defaultSettings.conversationTranslation,
        provider: "google",
      },
    };
    renderView();

    expect(
      await screen.findByText(/记忆生成当前已关闭：即使绑定就绪也不会发起提炼/),
    ).toBeTruthy();
    expect(
      screen.getByText(
        /卡片翻译当前切在非 AI 预留渠道：AI 绑定在切回「宿主机 CLI」前不会生效/,
      ),
    ).toBeTruthy();
  });
});
