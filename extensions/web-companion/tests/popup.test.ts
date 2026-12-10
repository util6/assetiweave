/* @vitest-environment jsdom */
import { describe, expect, it, vi } from "vitest";
import { renderPopup } from "@/popup/view";
import type { PopupRequest, PopupSnapshot } from "@/shared/messages";

function snapshot(overrides: Partial<PopupSnapshot> = {}): PopupSnapshot {
  return {
    connection: "unpaired",
    paired: false,
    settings: { port: 47329, intervalMinutes: 30 },
    lastSyncAt: null,
    lastError: null,
    discoveredAccounts: [],
    ...overrides,
  };
}

function render(state: PopupSnapshot): { root: HTMLElement; send: ReturnType<typeof vi.fn> } {
  const root = document.createElement("main");
  const send = vi.fn(async (_request: PopupRequest) => {});
  renderPopup(root, state, { send });
  return { root, send };
}

describe("popup view", () => {
  it("shows the bridge port default and a pairing code field when unpaired", () => {
    const { root } = render(snapshot());

    const inputs = root.querySelectorAll("input");
    expect((inputs[0] as HTMLInputElement).value).toBe("47329");
    expect((inputs[2] as HTMLInputElement).placeholder).toBe("1234-5678");
    expect(root.textContent).toContain("未配对");
  });

  it("sends the pairing code entered by the user", () => {
    const { root, send } = render(snapshot());
    const codeInput = root.querySelectorAll("input")[2] as HTMLInputElement;
    codeInput.value = "1234-5678";

    const pairButton = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "配对",
    );
    pairButton?.click();

    expect(send).toHaveBeenCalledWith({ type: "pair", code: "1234-5678" });
  });

  it("offers unbind instead of pairing once paired", () => {
    const { root, send } = render(snapshot({ paired: true, connection: "online" }));

    const unbind = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "解绑",
    );
    unbind?.click();

    expect(send).toHaveBeenCalledWith({ type: "unpair" });
    expect(root.textContent).toContain("已连接");
  });

  it("lists discovered Gemini accounts", () => {
    const { root } = render(
      snapshot({
        discoveredAccounts: [
          { site_id: "gemini-web", account_identifier: "alice@x.com", display_name: "Alice" },
          { site_id: "gemini-web", account_identifier: "bob@x.com" },
        ],
      }),
    );

    const items = root.querySelectorAll(".popup-account");
    expect(items).toHaveLength(2);
    expect(items[0].textContent).toContain("Alice");
    expect(items[1].textContent).toContain("bob@x.com");
  });

  it("triggers a manual sync and shows the last sync time", () => {
    const { root, send } = render(
      snapshot({ paired: true, connection: "online", lastSyncAt: "2023-11-14T22:13:20.000Z" }),
    );

    const syncNow = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "立即同步",
    );
    syncNow?.click();

    expect(send).toHaveBeenCalledWith({ type: "sync-now" });
    expect(root.textContent).toContain("最近同步");
  });

  it("disables manual sync until the extension is paired", () => {
    const { root } = render(snapshot());

    const syncNow = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "立即同步",
    );
    expect((syncNow as HTMLButtonElement).disabled).toBe(true);
  });

  it("persists a custom port and interval", () => {
    const { root, send } = render(snapshot());
    const inputs = root.querySelectorAll("input");
    (inputs[0] as HTMLInputElement).value = "50000";
    (inputs[1] as HTMLInputElement).value = "0";

    const save = [...root.querySelectorAll("button")].find(
      (button) => button.textContent === "保存设置",
    );
    save?.click();

    expect(send).toHaveBeenCalledWith({
      type: "save-settings",
      settings: { port: 50000, intervalMinutes: 0 },
    });
  });
});
