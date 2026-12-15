/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  computeAnchoredPopoverPosition,
  useAnchoredPopover,
} from "./useAnchoredPopover";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function Harness({
  ignoreScrollInsidePopover = false,
  width = 320,
}: {
  ignoreScrollInsidePopover?: boolean;
  width?: number;
}) {
  const { open, position, popoverRef, toggle, triggerRef } = useAnchoredPopover(
    {
      dismissOnTouchStart: false,
      ignoreScrollInsidePopover,
      width,
    },
  );
  return (
    <>
      <button onClick={toggle} ref={triggerRef} type="button">
        trigger
      </button>
      {open ? (
        <div
          data-testid="popover"
          ref={popoverRef}
          style={{
            left: position.left,
            top: position.top,
            width: position.width,
          }}
        >
          <div data-testid="scrollable" />
        </div>
      ) : null}
    </>
  );
}

describe("computeAnchoredPopoverPosition", () => {
  it("clamps the width and left edge inside the viewport padding", () => {
    expect(
      computeAnchoredPopoverPosition(
        { bottom: 40, left: 900, top: 20 },
        1000,
        800,
        200,
        { width: 352 },
      ),
    ).toEqual({ left: 636, top: 48, width: 352 });

    expect(
      computeAnchoredPopoverPosition(
        { bottom: 40, left: 20, top: 20 },
        300,
        800,
        200,
        { width: 352 },
      ),
    ).toEqual({ left: 12, top: 48, width: 276 });
  });

  it("flips above the trigger when the popover would overflow the bottom", () => {
    expect(
      computeAnchoredPopoverPosition(
        { bottom: 700, left: 100, top: 660 },
        1000,
        800,
        200,
        { sideOffset: 8, viewportPadding: 12, width: 320 },
      ),
    ).toEqual({ left: 100, top: 452, width: 320 });
  });
});

describe("useAnchoredPopover", () => {
  it("drives the popover width from options and closes on outside click and Escape", () => {
    render(<Harness width={352} />);
    const trigger = screen.getByRole("button", { name: "trigger" });
    fireEvent.click(trigger);

    const popover = screen.getByTestId("popover");
    expect(popover.style.width).toBe("352px");
    expect(popover.style.left).toBe("12px");
    expect(popover.style.top).toBe("12px");

    fireEvent.mouseDown(document.body);
    expect(screen.queryByTestId("popover")).toBeNull();

    fireEvent.click(trigger);
    expect(screen.getByTestId("popover")).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByTestId("popover")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it("ignores scroll events originating inside the popover when configured", () => {
    render(<Harness ignoreScrollInsidePopover />);
    const trigger = screen.getByRole("button", { name: "trigger" });
    const rectSpy = vi.spyOn(trigger, "getBoundingClientRect");
    fireEvent.click(trigger);
    expect(rectSpy).toHaveBeenCalledTimes(1);

    fireEvent.scroll(screen.getByTestId("scrollable"));
    expect(rectSpy).toHaveBeenCalledTimes(1);

    fireEvent.scroll(window);
    expect(rectSpy).toHaveBeenCalledTimes(2);
  });
});
