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
import { NotificationBanner } from "../components/notifications/NotificationBanner";
import { useNotificationStore } from "../store/notifications/notificationStore";
import { appSettingsKey } from "../store/settings/settingsQueries";
import { defaultSettings } from "../store/settings/settingsSchema";
import { AppClosePrompt } from "./AppClosePrompt";

function renderClosePrompt() {
  const queryClient = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        staleTime: Infinity,
      },
    },
  });
  queryClient.setQueryData(appSettingsKey, {
    config_dir: "/tmp/config",
    config_path: "/tmp/config/settings.json",
    conversation_adapter_dir: "/tmp/adapters",
    settings: defaultSettings,
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <AppClosePrompt />
      <NotificationBanner />
    </QueryClientProvider>,
  );
}

const subscribeAppCloseRequestedMock = vi.hoisted(() => vi.fn());
const completeAppCloseMock = vi.hoisted(() => vi.fn());
const cancelAppClosePromptMock = vi.hoisted(() => vi.fn());
const runWindowActionMock = vi.hoisted(() => vi.fn());

vi.mock("../services/appLifecycle", () => ({
  cancelAppClosePrompt: cancelAppClosePromptMock,
  completeAppClose: completeAppCloseMock,
  subscribeAppCloseRequested: subscribeAppCloseRequestedMock,
}));

vi.mock("../services/windowChrome", () => ({
  runWindowAction: runWindowActionMock,
}));

vi.mock("../i18n/I18nProvider", () => ({
  useI18n: () => ({ t: (key: string) => key }),
}));

describe("AppClosePrompt", () => {
  let closeListener: (() => void) | undefined;

  beforeEach(() => {
    useNotificationStore.getState().clear();
    closeListener = undefined;
    subscribeAppCloseRequestedMock
      .mockReset()
      .mockImplementation(async (listener: () => void) => {
        closeListener = listener;
        return vi.fn();
      });
    completeAppCloseMock.mockReset().mockResolvedValue(undefined);
    cancelAppClosePromptMock.mockReset().mockResolvedValue(undefined);
    runWindowActionMock.mockReset().mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
    useNotificationStore.getState().clear();
  });

  it("shows the close prompt with backup enabled and confirms the selected choice", async () => {
    render(<AppClosePrompt />);
    await waitFor(() =>
      expect(subscribeAppCloseRequestedMock).toHaveBeenCalledWith(
        expect.any(Function),
      ),
    );

    act(() => closeListener?.());

    expect(screen.getByRole("dialog")).toBeTruthy();
    const backupCheckbox = screen.getByRole("checkbox", {
      name: "app.close.backupDatabase",
    }) as HTMLInputElement;
    expect(backupCheckbox.checked).toBe(true);
    fireEvent.click(backupCheckbox);
    expect(backupCheckbox.checked).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "app.close.confirm" }));

    await waitFor(() => {
      expect(completeAppCloseMock).toHaveBeenCalledWith(false);
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });

  it("allows dismissing the prompt without closing the app", async () => {
    render(<AppClosePrompt />);
    await waitFor(() =>
      expect(subscribeAppCloseRequestedMock).toHaveBeenCalled(),
    );
    act(() => closeListener?.());

    fireEvent.click(screen.getByRole("button", { name: "common.close" }));

    await waitFor(() => {
      expect(cancelAppClosePromptMock).toHaveBeenCalledTimes(1);
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });

  it("cancels the close request and minimizes the window", async () => {
    render(<AppClosePrompt />);
    await waitFor(() =>
      expect(subscribeAppCloseRequestedMock).toHaveBeenCalled(),
    );
    act(() => closeListener?.());

    fireEvent.click(screen.getByRole("button", { name: "app.close.minimize" }));

    await waitFor(() => {
      expect(cancelAppClosePromptMock).toHaveBeenCalledTimes(1);
      expect(runWindowActionMock).toHaveBeenCalledWith("minimize");
      expect(screen.queryByRole("dialog")).toBeNull();
    });

    act(() => closeListener?.());

    expect(
      (
        screen.getByRole("button", {
          name: "app.close.confirm",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
    expect(
      (
        screen.getByRole("checkbox", {
          name: "app.close.backupDatabase",
        }) as HTMLInputElement
      ).disabled,
    ).toBe(false);
  });

  it("broadcasts close, dismiss, and minimize failures to NotificationBanner without inline alerts", async () => {
    completeAppCloseMock.mockRejectedValueOnce(new Error("backup failed"));
    cancelAppClosePromptMock.mockRejectedValueOnce(new Error("dismiss failed"));
    runWindowActionMock.mockRejectedValueOnce(new Error("minimize failed"));

    renderClosePrompt();
    await waitFor(() =>
      expect(subscribeAppCloseRequestedMock).toHaveBeenCalled(),
    );
    act(() => closeListener?.());

    // Confirm close failure
    fireEvent.click(screen.getByRole("button", { name: "app.close.confirm" }));
    const confirmRegion = await screen.findByRole("region", {
      name: "notification.aria",
      hidden: true,
    });
    expect(confirmRegion.textContent).toContain("backup failed");
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
    expect(
      (
        screen.getByRole("button", {
          name: "app.close.confirm",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);

    // Dismiss failure
    useNotificationStore.getState().clear();
    fireEvent.click(screen.getByRole("button", { name: "common.close" }));
    const dismissRegion = await screen.findByRole("region", {
      name: "notification.aria",
      hidden: true,
    });
    expect(dismissRegion.textContent).toContain("dismiss failed");
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
    expect(
      (
        screen.getByRole("button", {
          name: "app.close.minimize",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);

    // Minimize failure
    useNotificationStore.getState().clear();
    fireEvent.click(screen.getByRole("button", { name: "app.close.minimize" }));
    const minimizeRegion = await screen.findByRole("region", {
      name: "notification.aria",
      hidden: true,
    });
    expect(minimizeRegion.textContent).toContain("minimize failed");
    expect(within(screen.getByRole("dialog")).queryByRole("alert")).toBeNull();
    expect(screen.getByRole("dialog")).toBeTruthy();
  });
});
