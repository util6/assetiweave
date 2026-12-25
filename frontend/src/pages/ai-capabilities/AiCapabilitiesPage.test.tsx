// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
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
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import { useAppUiStore } from "../../store/ui/appUiStore";
import { AiCapabilitiesPage } from "./AiCapabilitiesPage";

vi.mock("../../services/aiBindings", () => ({
  listAiBusinessBindings: async () => ({
    slots: [
      {
        slot: "translation.card",
        workloadClass: "stateless_ephemeral",
        requiredCapabilities: ["supports_stateless_inference"],
        providerInstanceId: "openai-direct",
        modelId: null,
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [
          {
            instanceId: "openai-direct",
            displayName: "OpenAI Direct",
            driver: "direct_http",
            driverLabel: "Direct HTTP",
            accountIdentifier: null,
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
            supportsEphemeralSession: true,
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
      {
        slot: "memory.recall",
        workloadClass: "stateful_tool_session",
        requiredCapabilities: ["supports_mcp_tools"],
        providerInstanceId: "opencode",
        modelId: null,
        repairReason: null,
        missingCapabilities: [],
        message: null,
        candidates: [
          {
            instanceId: "opencode",
            displayName: "OpenCode",
            driver: "generic_acp",
            driverLabel: "OpenCode",
            accountIdentifier: null,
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
            supportsEphemeralSession: true,
            supportsNativeSessionDelete: true,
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
  }),
}));

vi.mock("../../services/agentProviders", () => ({
  listProviderInstances: async () => [
    {
      instanceId: "openai-direct",
      driver: "direct_http",
      runtimeDriver: "direct_http",
      displayName: "OpenAI Direct",
      enabled: true,
      storageLayout: "native_primary",
      envVars: [],
      modelPreferences: [],
    },
    {
      instanceId: "opencode",
      driver: "generic_acp",
      runtimeDriver: "opencode",
      displayName: "OpenCode",
      enabled: true,
      storageLayout: "native_primary",
      envVars: [],
      modelPreferences: [],
    },
  ],
  checkProviderRuntime: vi.fn(),
  verifyProviderInstanceModel: vi.fn(),
}));

function renderPage(activeSubNavId = "bindings", onOpenAiProviders = vi.fn()) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  queryClient.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: { ...defaultSettings },
  });
  const ui = (subNavId: string) => (
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <TooltipProvider>
          <AiCapabilitiesPage
            activeSubNavId={subNavId}
            onOpenAiProviders={onOpenAiProviders}
          />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>
  );
  const rendered = render(ui(activeSubNavId));
  return {
    onOpenAiProviders,
    switchSubNav: (next: string) => rendered.rerender(ui(next)),
    ...rendered,
  };
}

describe("AiCapabilitiesPage (#532)", () => {
  beforeEach(() => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    resetWorkspaceUiStores();
    useAppUiStore.getState().clearAiCapabilitiesRequestedTab();
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("renders routing bindings as default landing view and deep-links direct_http vs acp slots to the right provider sub-tab", async () => {
    const { onOpenAiProviders, container } = renderPage("bindings");

    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    await waitFor(() => {
      expect(screen.getByText("对话卡片翻译")).toBeTruthy();
    });
    expect(screen.getByText("记忆深度召回")).toBeTruthy();

    const accountLinks = screen.getAllByRole("button", {
      name: /在「账号」中查看/,
    });
    fireEvent.click(accountLinks[0]!);
    expect(onOpenAiProviders).toHaveBeenCalledWith({
      tab: "api",
      instanceId: "openai-direct",
    });

    fireEvent.click(accountLinks[1]!);
    expect(onOpenAiProviders).toHaveBeenCalledWith({
      tab: "accounts",
      instanceId: "opencode",
    });
  });

  it("drops nested workspace tab bars and preserves single-chat draft across sub-navigation switches", async () => {
    const { switchSubNav, onOpenAiProviders } = renderPage("chat");

    expect(screen.queryByText(/智能体单聊 \(Single ACP\)/)).toBeNull();
    expect(screen.queryByRole("button", { name: "智能体账号库" })).toBeNull();

    const composer = screen.getByPlaceholderText(/发送指令/);
    fireEvent.change(composer, { target: { value: "保留这段未发送草稿" } });
    expect((composer as HTMLTextAreaElement).value).toBe("保留这段未发送草稿");

    fireEvent.click(screen.getByRole("button", { name: "AI 接入" }));
    expect(onOpenAiProviders).toHaveBeenCalledWith({ tab: "accounts" });

    switchSubNav("bindings");
    await waitFor(() => {
      expect(screen.getByText("对话卡片翻译")).toBeTruthy();
    });

    switchSubNav("team");
    expect(screen.getByPlaceholderText(/广播|发送/)).toBeTruthy();

    switchSubNav("chat");
    expect(
      (screen.getByPlaceholderText(/发送指令/) as HTMLTextAreaElement).value,
    ).toBe("保留这段未发送草稿");
  });
});
