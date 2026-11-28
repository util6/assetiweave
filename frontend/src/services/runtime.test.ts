/* @vitest-environment jsdom */
import { afterEach, describe, expect, it, vi } from "vitest";

import { isTauriRuntime } from "./runtime";

type TauriWindow = Window & {
  __TAURI_INTERNALS__?: unknown;
  __TAURI__?: unknown;
};

afterEach(() => {
  delete (window as TauriWindow).__TAURI_INTERNALS__;
  delete (window as TauriWindow).__TAURI__;
  vi.unstubAllGlobals();
});

describe("isTauriRuntime", () => {
  it("在没有 Tauri 全局标记的浏览器环境返回 false", () => {
    expect(isTauriRuntime()).toBe(false);
  });

  it("在存在 __TAURI_INTERNALS__ 标记的桌面环境返回 true", () => {
    (window as TauriWindow).__TAURI_INTERNALS__ = {};

    expect(isTauriRuntime()).toBe(true);
  });

  it("在仅存在 __TAURI__ 标记的桌面环境返回 true", () => {
    (window as TauriWindow).__TAURI__ = {};

    expect(isTauriRuntime()).toBe(true);
  });
});
