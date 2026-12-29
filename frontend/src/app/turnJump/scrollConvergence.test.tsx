/* @vitest-environment jsdom */
import { useRef } from "react";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  SCROLL_STABILIZE_WINDOW_MS,
  SCROLL_WAIT_FOR_TARGET_MS,
  useTurnPreviewScrollConvergence,
} from "./scrollConvergence";

function ConvergenceHarness({
  targetDomId,
  txId,
  active = true,
}: {
  targetDomId: string | null;
  txId: number | null;
  active?: boolean;
}) {
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  useTurnPreviewScrollConvergence({
    active,
    contentRef,
    scrollContainerRef,
    targetDomId,
    txId,
  });
  return (
    <div data-testid="scroller" ref={scrollContainerRef} tabIndex={0}>
      <div data-testid="content" ref={contentRef} />
    </div>
  );
}

describe("scrollConvergence prototype experiment", () => {
  const resizeCallbacks: ResizeObserverCallback[] = [];
  const originalResizeObserver = globalThis.ResizeObserver;
  const originalRaf = window.requestAnimationFrame;
  const originalCancelRaf = window.cancelAnimationFrame;

  beforeEach(() => {
    vi.useFakeTimers();
    resizeCallbacks.length = 0;
    globalThis.ResizeObserver = class MockResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        resizeCallbacks.push(cb);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    };
    let nextId = 1;
    const rafTimers = new Map<number, ReturnType<typeof setTimeout>>();
    window.requestAnimationFrame = (cb) => {
      const id = nextId++;
      rafTimers.set(
        id,
        setTimeout(() => {
          rafTimers.delete(id);
          cb(performance.now());
        }, 16),
      );
      return id;
    };
    window.cancelAnimationFrame = (id) => {
      const timer = rafTimers.get(id);
      if (timer !== undefined) {
        clearTimeout(timer);
        rafTimers.delete(id);
      }
    };
  });

  afterEach(() => {
    cleanup();
    globalThis.ResizeObserver = originalResizeObserver;
    window.requestAnimationFrame = originalRaf;
    window.cancelAnimationFrame = originalCancelRaf;
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("waits for delayed target mount, scrolls into view, focuses container with preventScroll, and re-aligns on content resize", async () => {
    const { getByTestId } = render(
      <ConvergenceHarness targetDomId="delayed-card" txId={1} />,
    );
    const scroller = getByTestId("scroller");
    const content = getByTestId("content");
    const focusSpy = vi.spyOn(scroller, "focus");

    act(() => {
      vi.advanceTimersByTime(32);
    });
    expect(focusSpy).not.toHaveBeenCalled();

    const target = document.createElement("div");
    target.id = "delayed-card";
    const scrollIntoViewSpy = vi.fn();
    target.scrollIntoView = scrollIntoViewSpy;
    await act(async () => {
      content.appendChild(target);
      await Promise.resolve();
      vi.advanceTimersByTime(32);
    });

    expect(scrollIntoViewSpy).toHaveBeenCalledTimes(1);
    expect(scrollIntoViewSpy).toHaveBeenCalledWith({
      behavior: "auto",
      block: "center",
    });
    expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });

    // 内容异步增高时自动重校正
    act(() => {
      for (const cb of resizeCallbacks) {
        cb([], {} as ResizeObserver);
      }
      vi.advanceTimersByTime(32);
    });
    expect(scrollIntoViewSpy).toHaveBeenCalledTimes(2);
    expect(focusSpy).toHaveBeenCalledTimes(1);

    // 稳定窗口结束后不再校正
    act(() => {
      vi.advanceTimersByTime(SCROLL_STABILIZE_WINDOW_MS + 50);
      for (const cb of resizeCallbacks) {
        cb([], {} as ResizeObserver);
      }
      vi.advanceTimersByTime(32);
    });
    expect(scrollIntoViewSpy).toHaveBeenCalledTimes(2);
  });

  it("immediately cancels re-alignment when user scrolls or presses navigation keys", () => {
    const { getByTestId } = render(
      <ConvergenceHarness targetDomId="card-interrupt" txId={2} />,
    );
    const scroller = getByTestId("scroller");
    const content = getByTestId("content");
    const target = document.createElement("div");
    target.id = "card-interrupt";
    const scrollIntoViewSpy = vi.fn();
    target.scrollIntoView = scrollIntoViewSpy;
    content.appendChild(target);

    act(() => {
      vi.advanceTimersByTime(32);
    });
    expect(scrollIntoViewSpy).toHaveBeenCalledTimes(1);

    // 用户滚动打断
    fireEvent.wheel(scroller);
    act(() => {
      for (const cb of resizeCallbacks) {
        cb([], {} as ResizeObserver);
      }
      vi.advanceTimersByTime(32);
    });
    expect(scrollIntoViewSpy).toHaveBeenCalledTimes(1);

    // 测试键盘滚动打断
    cleanup();
    const { getByTestId: getByTestId2 } = render(
      <ConvergenceHarness targetDomId="card-interrupt-2" txId={3} />,
    );
    const scroller2 = getByTestId2("scroller");
    const content2 = getByTestId2("content");
    const target2 = document.createElement("div");
    target2.id = "card-interrupt-2";
    const scrollIntoViewSpy2 = vi.fn();
    target2.scrollIntoView = scrollIntoViewSpy2;
    content2.appendChild(target2);

    act(() => {
      vi.advanceTimersByTime(32);
    });
    expect(scrollIntoViewSpy2).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(scroller2, { key: "ArrowDown" });
    act(() => {
      for (const cb of resizeCallbacks) {
        cb([], {} as ResizeObserver);
      }
      vi.advanceTimersByTime(SCROLL_WAIT_FOR_TARGET_MS);
    });
    expect(scrollIntoViewSpy2).toHaveBeenCalledTimes(1);
  });
});
