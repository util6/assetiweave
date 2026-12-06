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
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";
import { RuntimeManagementPage } from "./RuntimeManagementPage";

/**
 * 一级「运行时管理」的黑盒接缝（#379）：
 * 双视图切换、已装列表的数据合并、主动探活调用、启停写入、自定义补充模型、
 * `taskInvalidationRegistry` 全局刷新、`custom_command` 徽章去重，以及
 * 「ACP 市场」占位未被误实现成真逻辑。
 */
const listProviderStatuses = vi.fn();
const listProviderInstances = vi.fn();
const listProviderRuntimes = vi.fn();
const checkProviderRuntime = vi.fn();
const setProviderInstanceEnabled = vi.fn();
const updateProviderInstanceModels = vi.fn();
const registerCustomProviderRuntime = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  listProviderStatuses: () => listProviderStatuses(),
  listProviderInstances: () => listProviderInstances(),
  listProviderRuntimes: () => listProviderRuntimes(),
  checkProviderRuntime: (id: string) => checkProviderRuntime(id),
  setProviderInstanceEnabled: (id: string, enabled: boolean) =>
    setProviderInstanceEnabled(id, enabled),
  updateProviderInstanceModels: (id: string, models: string[]) =>
    updateProviderInstanceModels(id, models),
  registerCustomProviderRuntime: (input: unknown) =>
    registerCustomProviderRuntime(input),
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
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  version: "1.2.3",
  launchArgs: [],
  updatedAt: "2026-12-05T09:00:00Z",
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
  listProviderStatuses.mockResolvedValue([CLAUDE_STATUS]);
  listProviderInstances.mockResolvedValue([CLAUDE_INSTANCE]);
  listProviderRuntimes.mockResolvedValue([CLAUDE_RUNTIME]);
  checkProviderRuntime.mockResolvedValue({ id: "task-1" });
  setProviderInstanceEnabled.mockResolvedValue(CLAUDE_STATUS);
  updateProviderInstanceModels.mockResolvedValue(CLAUDE_STATUS);
  registerCustomProviderRuntime.mockResolvedValue({
    instanceId: "custom-acp-demo",
    driver: "generic_acp",
    runtimeDriver: "custom-acp-demo",
    displayName: "本地自研 ACP",
    enabled: true,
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
    expect(screen.queryByText("ACP 市场尚未接入")).toBeNull();
  });

  it("switches to the ACP market placeholder through the pill tabs", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");
    fireEvent.click(screen.getByRole("button", { name: /ACP 市场/ }));
    expect(await screen.findByText("ACP 市场尚未接入")).toBeTruthy();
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

  it("saves custom model supplements via the control-plane service", async () => {
    renderPage();
    await screen.findAllByText("Claude Code");

    const textarea = screen.getByPlaceholderText(
      /my-private-model/,
    ) as HTMLTextAreaElement;
    fireEvent.change(textarea, {
      target: { value: "my-private-model\n  second-model  " },
    });

    const saveButton = screen.getByRole("button", { name: /保存补充模型/ });
    expect((saveButton as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(saveButton);

    await waitFor(() => {
      expect(updateProviderInstanceModels).toHaveBeenCalledWith("claude", [
        "my-private-model",
        "second-model",
      ]);
    });
  });

  it("invalidates global provider caches when a ProviderOps task terminates", async () => {
    const queryClient = createTestQueryClient();
    queryClient.setQueryData(providerKeys.statuses(), [CLAUDE_STATUS]);
    queryClient.setQueryData(providerKeys.instances(), [CLAUDE_INSTANCE]);
    queryClient.setQueryData(providerKeys.runtimes(), [CLAUDE_RUNTIME]);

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

    // 列表行上「自定义命令」只展示一次，且不会重复衍生第二个同名运行时行。
    expect(screen.getAllByRole("button", { name: /本地自研 ACP/ })).toHaveLength(
      1,
    );
    expect(within(rowButton).getAllByText("自定义命令")).toHaveLength(1);

    fireEvent.click(rowButton);
    expect(await screen.findByText("~/bin/my-acp")).toBeTruthy();
  });
});
