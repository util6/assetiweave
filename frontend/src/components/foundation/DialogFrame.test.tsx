/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { createRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import {
  notify,
  useNotificationStore,
} from "../../store/notifications/notificationStore";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import { defaultSettings } from "../../store/settings/settingsSchema";
import { NotificationBanner } from "../notifications/NotificationBanner";

import { DialogFrame } from "./DialogFrame";

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
});

describe("DialogFrame", () => {
  it("closes on Escape when the dialog is interactive", () => {
    const onClose = vi.fn();

    render(
      <DialogFrame onClose={onClose} title="Edit source">
        <button type="button">Save</button>
      </DialogFrame>,
    );

    fireEvent.keyDown(document, { key: "Escape" });

    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("links the dialog to a screen-reader description when visible help text is omitted", () => {
    render(
      <DialogFrame onClose={() => undefined} title="Edit source">
        <button type="button">Save</button>
      </DialogFrame>,
    );

    const dialog = screen.getByRole("dialog");
    const descriptionId = dialog.getAttribute("aria-describedby");

    expect(descriptionId).toBeTruthy();
    expect(document.getElementById(descriptionId as string)?.textContent).toBe(
      "Edit source",
    );
  });

  it("does not close from Escape or the backdrop while busy", () => {
    const onClose = vi.fn();

    render(
      <DialogFrame busy onClose={onClose} title="Import source">
        <button type="button">Importing</button>
      </DialogFrame>,
    );

    fireEvent.keyDown(document, { key: "Escape" });
    const dialog = screen.getByRole("dialog");
    fireEvent.mouseDown(dialog.parentElement as HTMLElement);

    expect(onClose).not.toHaveBeenCalled();
  });

  it("focuses the requested control and keeps Tab focus inside the dialog", async () => {
    const initialFocusRef = createRef<HTMLInputElement>();

    render(
      <DialogFrame
        initialFocusRef={initialFocusRef}
        onClose={() => undefined}
        title="Create group"
      >
        <input ref={initialFocusRef} aria-label="Group name" />
        <button type="button">Create</button>
      </DialogFrame>,
    );

    await waitFor(() =>
      expect(document.activeElement).toBe(initialFocusRef.current),
    );

    const closeButton = screen.getByRole("button", { name: "Close" });
    const createButton = screen.getByRole("button", { name: "Create" });
    createButton.focus();
    fireEvent.keyDown(createButton, { key: "Tab" });

    expect(document.activeElement).toBe(closeButton);
  });

  it("restores focus to the control that opened the dialog", async () => {
    function Fixture() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <button onClick={() => setOpen(true)} type="button">
            Open dialog
          </button>
          {open && (
            <DialogFrame onClose={() => setOpen(false)} title="Confirm action">
              <button type="button">Confirm</button>
            </DialogFrame>
          )}
        </>
      );
    }

    render(<Fixture />);
    const trigger = screen.getByRole("button", { name: "Open dialog" });
    trigger.focus();
    fireEvent.click(trigger);
    fireEvent.keyDown(document, { key: "Escape" });

    await waitFor(() => expect(document.activeElement).toBe(trigger));
  });

  it("keeps overlay, container, and panel classes on their semantic layers", () => {
    render(
      <DialogFrame
        containerClassName="px-6 py-8"
        layer="top"
        onClose={() => undefined}
        overlayClassName="custom-overlay"
        title="Custom Layer Dialog"
      >
        <p>Layer content</p>
      </DialogFrame>,
    );

    const dialog = screen.getByRole("dialog");
    const container = dialog.parentElement;
    const overlay = container?.previousElementSibling;

    expect(container?.className).toContain("px-6");
    expect(container?.className).toContain("py-8");
    expect(container?.className).toContain("z-[70]");
    expect(container?.className).not.toContain("custom-overlay");
    expect(overlay?.className).toContain("custom-overlay");
    expect(overlay?.className).toContain("z-[70]");
  });

  it("applies containerClassName to the dialog content container", () => {
    render(
      <DialogFrame
        containerClassName="custom-container-class"
        onClose={() => undefined}
        title="Custom Container Dialog"
      >
        <p>Content</p>
      </DialogFrame>,
    );

    const dialog = screen.getByRole("dialog");
    const container = dialog.parentElement;

    expect(container?.className).toContain("custom-container-class");
  });

  it("does not trigger onClose when interacting with a resize separator handle", () => {
    const onClose = vi.fn();
    render(
      <DialogFrame onClose={onClose} title="Resizable Dialog">
        <div>
          <div
            aria-label="Resize"
            className="ui-resize-handle"
            role="separator"
          >
            Separator
          </div>
        </div>
      </DialogFrame>,
    );

    const separator = screen.getByRole("separator", { name: "Resize" });
    fireEvent.pointerDown(separator);
    fireEvent.click(separator);

    expect(onClose).not.toHaveBeenCalled();
  });

  it("keeps top-right NotificationBanner above top layer modals and does not close modal when dismissing a notification", async () => {
    const onClose = vi.fn();
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    queryClient.setQueryData(appSettingsKey, {
      config_dir: "/tmp/config",
      config_path: "/tmp/config/settings.json",
      conversation_adapter_dir: "/tmp/adapters",
      settings: defaultSettings,
    });
    const i18n = createAppI18nSync("zh");

    notify.error("弹窗内提交失败");

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider i18n={i18n}>
          <DialogFrame layer="top" onClose={onClose} title="Top Modal">
            <p>Modal content</p>
          </DialogFrame>
          <NotificationBanner />
        </I18nProvider>
      </QueryClientProvider>,
    );

    // Wait for DialogFrame portal mount and Radix DismissableLayer pointerdown registration tick
    await waitFor(() =>
      expect(
        screen.getByRole("dialog").closest("[data-radix-portal]") ??
          document.body.contains(screen.getByRole("dialog")),
      ).toBeTruthy(),
    );
    await new Promise((resolve) => setTimeout(resolve, 0));

    const dialog = screen.getByRole("dialog");
    const dialogContainer = dialog.parentElement;
    const notificationRegion = screen.getByRole("region", {
      name: "通知消息",
      hidden: true,
    });
    const notificationCard =
      notificationRegion.querySelector(".ui-notification");
    expect(dialogContainer?.className).toContain("z-[70]");
    expect(notificationRegion.className).toContain("z-[95]");
    expect(notificationCard?.className).toContain("pointer-events-auto");

    const closeNotificationButton = screen.getByRole("button", {
      name: "关闭通知",
      hidden: true,
    });
    fireEvent.pointerDown(closeNotificationButton);
    fireEvent.click(closeNotificationButton);

    expect(screen.queryByText("弹窗内提交失败")).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
  });
});
