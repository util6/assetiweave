// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RuntimeEngineLedgerView } from "./RuntimeEngineLedgerView";
import type {
  ProviderInstanceView,
  ProviderRuntimeView,
  ProviderStatusSnapshot,
} from "../../types/agentProviders";

const checkProviderRuntimeMock = vi.hoisted(() => vi.fn());
const listStatusesMock = vi.hoisted(() => vi.fn());
const listInstancesMock = vi.hoisted(() => vi.fn());
const listRuntimesMock = vi.hoisted(() => vi.fn());

vi.mock("../../store/notifications/notificationStore", () => ({
  notify: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
  },
}));

vi.mock("../../services/agentProviders", () => ({
  checkProviderRuntime: (instanceId: string) =>
    checkProviderRuntimeMock(instanceId),
  listProviderStatuses: () => listStatusesMock(),
  listProviderInstances: () => listInstancesMock(),
  listProviderRuntimes: () => listRuntimesMock(),
  registerCustomProviderRuntime: vi.fn(),
}));

vi.mock("../layout/ResizableColumns", () => ({
  ResizableColumns: ({ children }: { children: React.ReactNode }) => (
    <div>{children}</div>
  ),
}));

const CLAUDE_NATIVE: ProviderInstanceView = {
  instanceId: "claude",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Native",
  enabled: true,
  storageLayout: "native_primary",
  isDefaultForDriver: false,
};

const CLAUDE_WORK: ProviderInstanceView = {
  instanceId: "claude-work",
  driver: "claude",
  runtimeDriver: "claude",
  displayName: "Claude Team",
  enabled: true,
  storageLayout: "auth_overlay",
  isDefaultForDriver: true,
};

const CLAUDE_STATUS: ProviderStatusSnapshot = {
  instance_id: "claude-work",
  driver: "claude",
  display_name: "Claude Team",
  enabled: true,
  installed: true,
  available: true,
  state: "ready",
  auth_status: "authenticated",
  version: "2.0.0",
  probed_version: "2.0.0",
  capabilities: { probe_state: "confirmed", supports_text_generation: true },
  models: [],
  checked_at: "2026-12-13T00:00:00Z",
};

const CLAUDE_RUNTIME: ProviderRuntimeView = {
  driver: "claude",
  source: "system_path",
  form: "binary_archive",
  binaryPath: "/usr/local/bin/claude",
  version: "2.0.0",
  launchArgs: [],
  updatedAt: "2026-12-13T00:00:00Z",
};

function renderView() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <RuntimeEngineLedgerView />
    </QueryClientProvider>,
  );
}

describe("RuntimeEngineLedgerView", () => {
  beforeEach(() => {
    if (!Element.prototype.scrollIntoView) {
      Element.prototype.scrollIntoView = vi.fn();
    }
    checkProviderRuntimeMock.mockReset().mockResolvedValue({
      id: "task-1",
      kind: "providerops",
      title: "运行时探活",
      state: "running",
      stages: [],
      metrics: [],
      failures: [],
      capabilities: { cancellable: false, retryable: false },
      revision: 1,
    });
    listStatusesMock.mockResolvedValue([CLAUDE_STATUS]);
    listInstancesMock.mockResolvedValue([CLAUDE_NATIVE, CLAUDE_WORK]);
    listRuntimesMock.mockResolvedValue([CLAUDE_RUNTIME]);
  });

  afterEach(() => {
    cleanup();
  });

  it("defaults in-place probe to driver's default account and triggers checkProviderRuntime", async () => {
    renderView();

    const probeBtn = await screen.findByRole("button", { name: "立即探活" });
    expect((probeBtn as HTMLButtonElement).disabled).toBe(false);
    expect(screen.getByText("Claude Team（默认）")).toBeTruthy();

    fireEvent.click(probeBtn);
    await waitFor(() => {
      expect(checkProviderRuntimeMock).toHaveBeenCalledWith("claude-work");
    });
  });

  it("allows switching the target account before probing and updates capability matrix to selected account", async () => {
    listStatusesMock.mockResolvedValue([
      CLAUDE_STATUS,
      {
        ...CLAUDE_STATUS,
        instance_id: "claude",
        probed_version: "1.9.0",
        capabilities: { probe_state: "unprobed", supports_text_generation: false },
      },
    ]);
    renderView();

    expect(await screen.findByText(/v2\.0\.0/)).toBeTruthy();

    const selectTrigger = await screen.findByLabelText("选择探活账号");
    fireEvent.click(selectTrigger);
    const nativeOption = await screen.findByText("Claude Native");
    fireEvent.click(nativeOption);

    expect(screen.getAllByText("待探活确认").length).toBeGreaterThan(0);
    const probeBtn = screen.getByRole("button", { name: "立即探活" });
    fireEvent.click(probeBtn);
    await waitFor(() => {
      expect(checkProviderRuntimeMock).toHaveBeenCalledWith("claude");
    });
  });

  it("disables in-place probing when the engine has no enabled account", async () => {
    listInstancesMock.mockResolvedValue([
      { ...CLAUDE_NATIVE, enabled: false },
    ]);
    renderView();

    const probeBtn = await screen.findByRole("button", { name: "立即探活" });
    expect((probeBtn as HTMLButtonElement).disabled).toBe(true);
    expect(
      screen.getByText(/当前引擎没有已启用账号，无法发起探活/),
    ).toBeTruthy();
  });
});
