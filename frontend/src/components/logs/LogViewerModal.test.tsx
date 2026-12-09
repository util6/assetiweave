// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { NotificationBanner } from "../notifications/NotificationBanner";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import * as logService from "../../services/logService";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { LogViewerModal } from "./LogViewerModal";

function createTestQueryClient() {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: Infinity,
      },
    },
  });
  client.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: defaultSettings,
  });
  return client;
}

function renderLogViewer(open = true) {
  const queryClient = createTestQueryClient();
  const i18n = createAppI18nSync("zh");
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <LogViewerModal open={open} onClose={vi.fn()} />
        <NotificationBanner />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

const sampleSnapshot: logService.LogSnapshot = {
  log_dir_path: "/Users/demo/.assetiweave/logs",
  log_file_path: "/Users/demo/.assetiweave/logs/app.log",
  log_file_name: "app.log",
  content: "2026-12-08T10:00:00Z INFO ready",
  line_limit: 200,
  file_size: 128,
  modified_at_ms: Date.now(),
  available_files: [
    {
      log_file_path: "/Users/demo/.assetiweave/logs/app.log",
      log_file_name: "app.log",
      file_size: 128,
      modified_at_ms: Date.now(),
    },
  ],
};

describe("LogViewerModal", () => {
  beforeEach(() => {
    useNotificationStore.getState().clear();
    vi.spyOn(logService, "writeOperationLog").mockResolvedValue(undefined);
    vi.spyOn(logService, "openLogDirectory").mockResolvedValue(undefined);
    vi.spyOn(logService, "getLogSnapshot").mockResolvedValue(sampleSnapshot);
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanup();
    useNotificationStore.getState().clear();
    vi.restoreAllMocks();
  });

  it("broadcasts initial load error to NotificationBanner without rendering inline .log-viewer-error", async () => {
    vi.spyOn(logService, "getLogSnapshot").mockRejectedValueOnce(
      new Error("read snapshot failed"),
    );

    const { container } = renderLogViewer(true);

    const notificationRegion = await screen.findByRole("region", {
      name: "通知消息",
      hidden: true,
    });
    expect(notificationRegion.textContent).toContain("read snapshot failed");
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
    expect(container.querySelector(".log-viewer-error")).toBeNull();
    expect(document.body.querySelector(".log-viewer-error")).toBeNull();
  });

  it("dedupes repeated identical polling errors after dismiss until manual refresh", async () => {
    vi.useFakeTimers();
    const getSnapshotSpy = vi
      .spyOn(logService, "getLogSnapshot")
      .mockRejectedValue(new Error("poll timeout"));

    renderLogViewer(true);

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(
      screen.getByRole("region", { name: "通知消息", hidden: true })
        .textContent,
    ).toContain("poll timeout");

    // User dismisses the notification
    fireEvent.click(
      screen.getByRole("button", { name: "关闭通知", hidden: true }),
    );
    expect(
      screen.queryByRole("region", { name: "通知消息", hidden: true }),
    ).toBeNull();

    // Advance past 1s polling tick -> identical error should NOT re-open banner
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1100);
    });
    expect(getSnapshotSpy.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(
      screen.queryByRole("region", { name: "通知消息", hidden: true }),
    ).toBeNull();

    // Manual refresh triggers showLoading=true and re-notifies on failure
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(
      screen.getByRole("region", { name: "通知消息", hidden: true })
        .textContent,
    ).toContain("poll timeout");
  });

  it("broadcasts copy logs, copy path, and open directory errors to NotificationBanner", async () => {
    const writeTextMock = vi
      .fn()
      .mockRejectedValue(new Error("clipboard denied"));
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: writeTextMock },
    });
    vi.spyOn(logService, "openLogDirectory").mockRejectedValueOnce(
      new Error("cannot open dir"),
    );

    renderLogViewer(true);
    await waitFor(() =>
      expect(screen.getByText("2026-12-08T10:00:00Z INFO ready")).toBeTruthy(),
    );

    fireEvent.click(screen.getByRole("button", { name: "复制 日志" }));
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("clipboard denied"),
          ),
      ).toBe(true),
    );
    expect(document.body.querySelector(".log-viewer-error")).toBeNull();

    useNotificationStore.getState().clear();
    fireEvent.click(screen.getByRole("button", { name: "复制 文件位置" }));
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) =>
              n.tone === "error" && n.message?.includes("clipboard denied"),
          ),
      ).toBe(true),
    );
    expect(document.body.querySelector(".log-viewer-error")).toBeNull();

    useNotificationStore.getState().clear();
    fireEvent.click(screen.getByRole("button", { name: "打开 日志目录" }));
    await waitFor(() =>
      expect(
        useNotificationStore
          .getState()
          .notifications.some(
            (n) => n.tone === "error" && n.message?.includes("cannot open dir"),
          ),
      ).toBe(true),
    );
    expect(document.body.querySelector(".log-viewer-error")).toBeNull();
  });
});
