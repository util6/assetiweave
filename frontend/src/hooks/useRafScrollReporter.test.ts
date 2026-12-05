/* @vitest-environment jsdom */
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useRafScrollReporter } from "./useRafScrollReporter";

describe("useRafScrollReporter", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  it("coalesces high-frequency scroll events into a single per-frame report", () => {
    const onReport = vi.fn();
    const { result } = renderHook(() => useRafScrollReporter(onReport));

    result.current(10);
    result.current(20);
    result.current(30);
    expect(onReport).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(32);
    });

    expect(onReport).toHaveBeenCalledTimes(1);
    expect(onReport).toHaveBeenCalledWith(30);
  });

  it("flushes the last known offset when the list unmounts", () => {
    const onReport = vi.fn();
    const { result, unmount } = renderHook(() =>
      useRafScrollReporter(onReport),
    );

    result.current(120);
    unmount();

    expect(onReport).toHaveBeenCalledWith(120);
  });

  it("stays inert when no reporter is provided", () => {
    const { result } = renderHook(() => useRafScrollReporter(undefined));

    expect(() => result.current(42)).not.toThrow();
    act(() => {
      vi.advanceTimersByTime(32);
    });
  });
});
