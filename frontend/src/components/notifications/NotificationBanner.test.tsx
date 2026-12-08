// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import {
  notify,
  STARTUP_NOTIFICATION_ID,
  useNotificationStore,
} from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { NotificationBanner } from "./NotificationBanner";

function createTestQueryClient(showStartupNotification = true) {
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
    settings: {
      ...defaultSettings,
      showStartupNotification,
    },
  });
  return client;
}

function renderBanner(
  ui: ReactElement = <NotificationBanner />,
  options?: { showStartupNotification?: boolean; queryClient?: QueryClient },
) {
  const queryClient =
    options?.queryClient ??
    createTestQueryClient(options?.showStartupNotification ?? true);
  const i18n = createAppI18nSync("zh");
  const result = render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>{ui}</I18nProvider>
    </QueryClientProvider>,
  );
  return { ...result, queryClient };
}

describe("NotificationBanner", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-08T12:00:00.000Z"));
    useNotificationStore.getState().clear();
  });

  afterEach(() => {
    cleanup();
    useNotificationStore.getState().clear();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("renders store notifications as a fixed root overlay above modals with up to 3 stacked items", () => {
    renderBanner();

    expect(screen.queryByRole("region", { name: "通知消息" })).toBeNull();

    act(() => {
      notify.info("第一条通知");
      notify.success("第二条通知");
      notify.warning("第三条通知");
      notify.error("第四条通知");
    });

    const shell = screen.getByRole("region", { name: "通知消息" });
    expect(shell.className).toContain("fixed");
    expect(shell.className).toContain(
      "top-[calc(var(--app-window-titlebar-height)+12px)]",
    );
    expect(shell.className).toContain("right-[var(--app-page-x)]");
    expect(shell.className).toContain("z-[95]");
    expect(shell.className).toContain("pointer-events-none");
    expect(shell.className).not.toContain("absolute");
    expect(shell.className).not.toContain("sticky");

    expect(screen.queryByText("第一条通知")).toBeNull();
    expect(screen.getByText("第二条通知")).toBeTruthy();
    expect(screen.getByText("第三条通知")).toBeTruthy();
    expect(screen.getByText("第四条通知")).toBeTruthy();

    const cards = shell.querySelectorAll(".ui-notification");
    expect(cards).toHaveLength(3);
    expect(cards[0]?.className).toContain("pointer-events-auto");

    const closeButtons = screen.getAllByRole("button", { name: "关闭通知" });
    expect(closeButtons).toHaveLength(3);
    fireEvent.click(closeButtons[0]);

    expect(screen.queryByText("第四条通知")).toBeNull();
    expect(screen.getByText("第三条通知")).toBeTruthy();
    expect(screen.getByText("第二条通知")).toBeTruthy();
  });

  it("supports transitional explicit notification prop for legacy callers", () => {
    const onDismiss = vi.fn();
    renderBanner(
      <NotificationBanner
        notification={{ id: "legacy-1", tone: "success", message: "已完成" }}
        onDismiss={onDismiss}
      />,
    );

    expect(screen.getByText("已完成")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "关闭通知" }));
    expect(onDismiss).toHaveBeenCalledWith("legacy-1");
  });

  it("auto-dismisses after 4s/8s/custom duration, pauses on hover or internal focus, and resets timer on dedupeKey update", async () => {
    renderBanner();

    act(() => {
      notify.success("四秒后消失");
      notify.info("带动作通知", {
        action: { label: "查看", onClick: vi.fn() },
      });
      notify.warning("八秒警告");
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3999);
    });
    expect(screen.getByText("四秒后消失")).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(screen.queryByText("四秒后消失")).toBeNull();
    expect(screen.getByText("带动作通知")).toBeTruthy();
    expect(screen.getByText("八秒警告")).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    expect(screen.queryByText("带动作通知")).toBeNull();
    expect(screen.queryByText("八秒警告")).toBeNull();

    // Hover pause and remaining time resume
    act(() => {
      notify.info("悬停暂停测试", { durationMs: 4000 });
    });
    const hoverCard = screen.getByRole("status");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    fireEvent.mouseEnter(hoverCard);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    expect(screen.getByText("悬停暂停测试")).toBeTruthy();

    fireEvent.mouseLeave(hoverCard);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2499);
    });
    expect(screen.getByText("悬停暂停测试")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(screen.queryByText("悬停暂停测试")).toBeNull();

    // Focus pause stays active while moving focus between controls inside card, then resumes on blur outside
    act(() => {
      notify.info("聚焦暂停测试", { durationMs: 4000 });
    });
    const focusCard = screen.getByRole("status");
    const copyBtn = screen.getByRole("button", { name: "复制内容" });
    const closeBtn = screen.getByRole("button", { name: "关闭通知" });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    fireEvent.focus(copyBtn);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getByText("聚焦暂停测试")).toBeTruthy();

    // Move focus within the same card
    fireEvent.blur(copyBtn, { relatedTarget: closeBtn });
    fireEvent.focus(closeBtn);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(screen.getByText("聚焦暂停测试")).toBeTruthy();

    // Move focus outside the card
    fireEvent.blur(focusCard, { relatedTarget: document.body });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2999);
    });
    expect(screen.getByText("聚焦暂停测试")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(screen.queryByText("聚焦暂停测试")).toBeNull();

    // dedupeKey update resets the timer in place
    act(() => {
      notify.info("去重消息 v1", { dedupeKey: "sync-status" });
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3500);
    });
    expect(screen.getByText("去重消息 v1")).toBeTruthy();

    act(() => {
      notify.info("去重消息 v2", { dedupeKey: "sync-status" });
    });
    expect(screen.queryByText("去重消息 v1")).toBeNull();
    expect(screen.getByText("去重消息 v2")).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(3999);
    });
    expect(screen.getByText("去重消息 v2")).toBeTruthy();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(screen.queryByText("去重消息 v2")).toBeNull();
  });

  it("collapses long messages to 3 lines, expands while pausing timer, collapses to resume, and copies full message", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    renderBanner();

    const longMessage =
      "Error line 1: failed to reach backend endpoint\nError line 2: connection refused on local socket\nError line 3: retrying with exponential backoff\nError line 4: please verify the service status and check logs for complete diagnostics";

    act(() => {
      notify.error(longMessage);
    });

    const messageEl = screen.getByText((content) =>
      content.includes("Error line 4"),
    );
    expect(messageEl.className).toContain("line-clamp-3");
    expect(messageEl.className).toContain("whitespace-pre-wrap");
    expect(messageEl.className).toContain("break-words");
    expect(messageEl.className).not.toContain("whitespace-nowrap");
    expect(messageEl.className).not.toContain("text-ellipsis");

    const card = screen.getByRole("alert");
    const expandButton = screen.getByRole("button", { name: "展开全文" });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });

    fireEvent.click(expandButton);
    expect(messageEl.className).not.toContain("line-clamp-3");
    expect(screen.getByRole("button", { name: "收起" })).toBeTruthy();

    // Even if mouse is not over the card and focus leaves, expanded keeps timer paused
    fireEvent.mouseLeave(card);
    fireEvent.blur(card, { relatedTarget: document.body });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(12000);
    });
    expect(
      screen.getByText((content) => content.includes("Error line 4")),
    ).toBeTruthy();

    // Copy full message works even while collapsed/expanded
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "复制内容" }));
      await Promise.resolve();
    });
    expect(writeText).toHaveBeenCalledWith(longMessage);
    expect(screen.getByRole("button", { name: "已复制" })).toBeTruthy();

    // Collapse back resumes remaining ~6000ms countdown
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    expect(messageEl.className).toContain("line-clamp-3");
    fireEvent.blur(card, { relatedTarget: document.body });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5999);
    });
    expect(
      screen.getByText((content) => content.includes("Error line 4")),
    ).toBeTruthy();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(
      screen.queryByText((content) => content.includes("Error line 4")),
    ).toBeNull();
  });

  it("executes action callback and dismisses notification, and clears startup notification when setting disables", async () => {
    const onUndo = vi.fn();
    const { queryClient } = renderBanner(undefined, {
      showStartupNotification: true,
    });

    act(() => {
      notify.show({
        id: STARTUP_NOTIFICATION_ID,
        dedupeKey: STARTUP_NOTIFICATION_ID,
        tone: "success",
        messageKey: "notification.ready",
      });
      notify.info("已忽略条目", {
        action: { label: "恢复", onClick: onUndo },
      });
    });

    expect(
      screen.getByText(
        "通知消息出口已就绪，后续账号切换、扫描完成、部署结果都可以在这里展示。",
      ),
    ).toBeTruthy();
    expect(screen.getByText("已忽略条目")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    expect(onUndo).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("已忽略条目")).toBeNull();

    // Push another unrelated notice and then disable startup notification setting
    act(() => {
      notify.warning("保留的警告消息");
    });

    await act(async () => {
      queryClient.setQueryData(appSettingsKey, {
        config_dir: "/tmp/config",
        config_path: "/tmp/config/settings.json",
        conversation_adapter_dir: "/tmp/adapters",
        settings: {
          ...defaultSettings,
          showStartupNotification: false,
        },
      });
      await vi.advanceTimersByTimeAsync(0);
    });

    expect(
      screen.queryByText(
        "通知消息出口已就绪，后续账号切换、扫描完成、部署结果都可以在这里展示。",
      ),
    ).toBeNull();
    expect(screen.getByText("保留的警告消息")).toBeTruthy();
  });
});
