// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AiBusinessBindingsView } from "./AiBusinessBindingsView";
import { aiBusinessBindingsKey } from "../../../store/settings/aiBindings";
import { defaultSettings } from "../../../store/settings/settingsSchema";
import type { AiBusinessBindingsView as BindingsView } from "../../../store/settings/aiBindings";

const updateSettingMock = vi.hoisted(() => vi.fn());
const checkProviderRuntimeMock = vi.hoisted(() => vi.fn());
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
}));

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
            models: [
              { slug: "opencode/hy3", name: "Hy3", isDefault: true },
              { slug: "opencode/other", name: "Other", isDefault: false },
            ],
            defaultModel: "opencode/hy3",
          },
          {
            instanceId: "antigravity",
            displayName: "Antigravity",
            enabled: true,
            available: true,
            probeState: "confirmed",
            selectable: false,
            missingCapabilities: ["ephemeral_session"],
            unconfirmed: false,
            models: [],
            defaultModel: null,
          },
          {
            instanceId: "never-probed",
            displayName: "Never Probed",
            enabled: true,
            available: true,
            probeState: "unprobed",
            selectable: false,
            missingCapabilities: [],
            unconfirmed: true,
            models: [],
            defaultModel: null,
          },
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
        candidates: [],
      },
      {
        slot: "memory.recall",
        workloadClass: "stateful_tool_session",
        requiredCapabilities: ["native_resume", "mcp_tools"],
        providerInstanceId: "opencode",
        modelId: "opencode/other",
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [],
      },
    ],
  };
}

function renderView(
  focusSlot: Parameters<typeof AiBusinessBindingsView>[0] = {},
) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  queryClient.setQueryData(aiBusinessBindingsKey, view());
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

  it("renders all four slots grouped by workload class with required capability pills", async () => {
    renderView();

    expect(await screen.findByText("对话卡片翻译")).toBeTruthy();
    expect(screen.getByText("提示词优化")).toBeTruthy();
    expect(screen.getByText("记忆认知提炼")).toBeTruthy();
    expect(screen.getByText("记忆深度召回")).toBeTruthy();

    // 分组标题与槽位的分类徽章同文案，因此按出现次数断言。
    expect(screen.getAllByText("无状态一次性任务").length).toBeGreaterThan(1);
    expect(
      screen.getAllByText("带工具的有状态会话任务").length,
    ).toBeGreaterThan(0);
    expect(screen.getAllByText("无痕单次执行").length).toBeGreaterThan(0);
    expect(screen.getAllByText("宿主 MCP 挂载").length).toBeGreaterThan(0);
  });

  it("keeps greyed candidates visible and names the specific reason", async () => {
    renderView();

    const trigger = await screen.findByLabelText("对话卡片翻译 运行时实例");
    trigger.click();

    // 置灰原因完全来自后端：实测不支持 vs 尚未探活确认能力，两者必须可区分。
    expect(await screen.findByText("实测不支持：无痕单次执行")).toBeTruthy();
    expect(screen.getByText("尚未探活确认能力")).toBeTruthy();
    expect(screen.getByText("Antigravity")).toBeTruthy();
    expect(screen.getByText("Never Probed")).toBeTruthy();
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
