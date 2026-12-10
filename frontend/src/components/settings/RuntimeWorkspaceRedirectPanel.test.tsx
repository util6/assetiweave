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
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import type { AcpRegistrySourceView } from "../../types/agentProviders";
import { NotificationBanner } from "../notifications/NotificationBanner";
import { RuntimeWorkspaceRedirectPanel } from "./RuntimeWorkspaceRedirectPanel";

const getAcpMarketRegistrySource = vi.fn();
const setAcpMarketRegistrySource = vi.fn();
const resetAcpMarketRegistrySource = vi.fn();
const refreshAcpMarketCatalog = vi.fn();

vi.mock("../../services/agentProviders", () => ({
  getAcpMarketRegistrySource: () => getAcpMarketRegistrySource(),
  setAcpMarketRegistrySource: (source: string) =>
    setAcpMarketRegistrySource(source),
  resetAcpMarketRegistrySource: () => resetAcpMarketRegistrySource(),
  refreshAcpMarketCatalog: () => refreshAcpMarketCatalog(),
}));

const CUSTOM: AcpRegistrySourceView = {
  source: "https://mirror.example/registry.json",
  origin: "database",
  defaultSource:
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json",
};

function renderPanel() {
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
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <div data-testid="redirect-panel-host">
          <RuntimeWorkspaceRedirectPanel
            onOpenAiBusinessBindings={vi.fn()}
            onOpenRuntimeWorkspace={vi.fn()}
          />
        </div>
        <NotificationBanner />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function sourceInput(): HTMLInputElement {
  return screen.getByLabelText("ACP 市场注册表源地址") as HTMLInputElement;
}

beforeEach(() => {
  useNotificationStore.getState().clear();
  getAcpMarketRegistrySource.mockResolvedValue(CUSTOM);
  setAcpMarketRegistrySource.mockResolvedValue({
    ...CUSTOM,
    source: "https://next.example/registry.json",
  });
  resetAcpMarketRegistrySource.mockResolvedValue({
    ...CUSTOM,
    source: CUSTOM.defaultSource,
    origin: "default",
  });
  refreshAcpMarketCatalog.mockResolvedValue({ id: "task-1" });
});

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
  vi.clearAllMocks();
});

describe("RuntimeWorkspaceRedirectPanel registry source", () => {
  it("shows the effective source and where it came from", async () => {
    renderPanel();
    await waitFor(() => {
      expect(sourceInput().value).toBe(CUSTOM.source);
    });
    expect(screen.getByText(/自定义已保存/)).toBeTruthy();
    expect(screen.getByText(new RegExp(CUSTOM.source))).toBeTruthy();
  });

  it("saves a trimmed source and asks the market to refresh", async () => {
    renderPanel();
    await waitFor(() => expect(sourceInput().value).toBe(CUSTOM.source));

    fireEvent.change(sourceInput(), {
      target: { value: "  https://next.example/registry.json  " },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() => {
      expect(setAcpMarketRegistrySource).toHaveBeenCalledWith(
        "https://next.example/registry.json",
      );
    });
    await waitFor(() => {
      expect(refreshAcpMarketCatalog).toHaveBeenCalled();
    });
    await waitFor(() => {
      expect(sourceInput().value).toBe("https://next.example/registry.json");
    });

    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(
      await within(region).findByText("已保存，ACP 市场正在刷新。"),
    ).toBeTruthy();
    expect(
      region.querySelector('.ui-notification[data-tone="success"]'),
    ).toBeTruthy();
    const panelHost = screen.getByTestId("redirect-panel-host");
    expect(within(panelHost).queryByRole("status")).toBeNull();
    expect(
      within(panelHost).queryByText("已保存，ACP 市场正在刷新。"),
    ).toBeNull();
  });

  it("restores the official default without calling save", async () => {
    renderPanel();
    await waitFor(() => expect(sourceInput().value).toBe(CUSTOM.source));

    fireEvent.click(screen.getByRole("button", { name: /恢复默认/ }));

    await waitFor(() => {
      expect(resetAcpMarketRegistrySource).toHaveBeenCalledTimes(1);
    });
    expect(setAcpMarketRegistrySource).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(sourceInput().value).toBe(CUSTOM.defaultSource);
    });

    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(
      await within(region).findByText("已保存，ACP 市场正在刷新。"),
    ).toBeTruthy();
    expect(
      region.querySelector('.ui-notification[data-tone="success"]'),
    ).toBeTruthy();
    const panelHost = screen.getByTestId("redirect-panel-host");
    expect(within(panelHost).queryByRole("status")).toBeNull();
    expect(
      within(panelHost).queryByText("已保存，ACP 市场正在刷新。"),
    ).toBeNull();
  });

  it("surfaces a backend validation failure and skips the refresh", async () => {
    setAcpMarketRegistrySource.mockRejectedValueOnce("本地注册表源路径不存在");
    renderPanel();
    await waitFor(() => expect(sourceInput().value).toBe(CUSTOM.source));

    fireEvent.change(sourceInput(), {
      target: { value: "/definitely/not/here/registry.json" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    const region = await screen.findByRole("region", { name: "通知消息" });
    expect(
      await within(region).findByText("本地注册表源路径不存在"),
    ).toBeTruthy();
    expect(
      region.querySelector('.ui-notification[data-tone="error"]'),
    ).toBeTruthy();
    const panelHost = screen.getByTestId("redirect-panel-host");
    expect(within(panelHost).queryByRole("status")).toBeNull();
    expect(within(panelHost).queryByText("本地注册表源路径不存在")).toBeNull();
    expect(refreshAcpMarketCatalog).not.toHaveBeenCalled();
    expect(sourceInput().value).toBe("/definitely/not/here/registry.json");
  });
});
