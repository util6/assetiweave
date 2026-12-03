/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, useI18n } from "../../../i18n/I18nProvider";
import { WebAccountTakeoverNotice } from "./WebAccountTakeoverNotice";

function Harness({
  browserEngine = "chrome" as "chrome" | "edge" | null,
  onCancel = vi.fn(),
}: {
  browserEngine?: "chrome" | "edge" | null;
  onCancel?: () => void | Promise<void>;
}) {
  const { t } = useI18n();
  return (
    <WebAccountTakeoverNotice
      accountLabel="anna@openai.com"
      browserEngine={browserEngine}
      onCancel={onCancel}
      t={t}
    />
  );
}

function createMockLocalStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: () => values.clear(),
    getItem: (key: string) => values.get(key) ?? null,
    key: (index: number) => Array.from(values.keys())[index] ?? null,
    removeItem: (key: string) => {
      values.delete(key);
    },
    setItem: (key: string, value: string) => {
      values.set(key, value);
    },
  };
}

describe("WebAccountTakeoverNotice", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", createMockLocalStorage());
    localStorage.setItem("assetiweave.locale", "zh");
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("renders title and description with the browser engine", () => {
    render(
      <I18nProvider>
        <Harness browserEngine="edge" />
      </I18nProvider>,
    );

    expect(screen.getByText("等待你在浏览器窗口中确认")).toBeDefined();
    expect(
      screen.getByText(
        "AssetIWeave 已在 Edge 中打开登录窗口，请在窗口内完成验证后继续。",
      ),
    ).toBeDefined();
    expect(screen.getByText("anna@openai.com")).toBeDefined();
  });

  it("falls back to Chrome when the engine is unknown", () => {
    render(
      <I18nProvider>
        <Harness browserEngine={null} />
      </I18nProvider>,
    );

    expect(screen.getByText(/已在 Chrome 中打开登录窗口/)).toBeDefined();
  });

  it("cancels from either footer action", () => {
    const onCancel = vi.fn();
    render(
      <I18nProvider>
        <Harness onCancel={onCancel} />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "跳过" }));
    expect(onCancel).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(onCancel).toHaveBeenCalledTimes(2);
  });

  it("offers no close button so the notice cannot be dismissed silently", () => {
    render(
      <I18nProvider>
        <Harness />
      </I18nProvider>,
    );

    expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
    expect(screen.getAllByRole("button")).toHaveLength(2);
  });
});
