// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
  useCollapsibleHeader,
} from "./CollapsibleHeader";
import { RenderSafeScrollSurface } from "./rendering/RenderSafeScrollSurface";

afterEach(cleanup);

const HEADER_TITLE = "Scroll Bounce Page";

interface ScrollGeometryStub {
  clientHeight: number;
  scrollHeight: number;
}

/** jsdom 没有布局：几何只能逐个元素桩，且必须 configurable 才能随视口变化重设。 */
function stubGeometry(surface: HTMLElement, geometry: ScrollGeometryStub) {
  Object.defineProperty(surface, "clientHeight", {
    configurable: true,
    value: geometry.clientHeight,
  });
  Object.defineProperty(surface, "scrollHeight", {
    configurable: true,
    value: geometry.scrollHeight,
  });
}

function scrollTo(surface: HTMLElement, scrollTop: number) {
  act(() => {
    surface.scrollTop = scrollTop;
    fireEvent.scroll(surface, { target: { scrollTop } });
  });
}

function headerShell() {
  const shell = screen.getByTestId("header").closest("[data-collapsed]");
  if (!shell) throw new Error("collapsible header shell not found");
  return shell as HTMLElement;
}

/** 只断言外部可观测状态：属性 + 可访问树里的标题可见性。 */
function expectHeaderVisibility(collapsed: boolean) {
  const shell = headerShell();
  expect(shell.getAttribute("data-collapsed")).toBe(String(collapsed));
  expect(shell.getAttribute("aria-hidden")).toBe(String(collapsed));
  if (collapsed) {
    expect(screen.queryByRole("heading", { name: HEADER_TITLE })).toBeNull();
    expect(
      screen.getByRole("heading", { name: HEADER_TITLE, hidden: true }),
    ).toBeTruthy();
  } else {
    expect(screen.getByRole("heading", { name: HEADER_TITLE })).toBeTruthy();
  }
}

function BounceHarness({
  layoutTransitionMs,
  surfaces = 1,
}: {
  layoutTransitionMs?: number;
  surfaces?: number;
}) {
  return (
    <CollapsibleHeaderProvider layoutTransitionMs={layoutTransitionMs}>
      <CollapsibleHeader>
        <h1 data-testid="header">{HEADER_TITLE}</h1>
      </CollapsibleHeader>
      <RenderSafeScrollSurface data-testid="scroll-surface">
        <div style={{ height: 2000 }}>Long Content</div>
      </RenderSafeScrollSurface>
      {surfaces > 1 ? (
        <RenderSafeScrollSurface data-testid="secondary-surface">
          <div style={{ height: 1200 }}>Secondary Content</div>
        </RenderSafeScrollSurface>
      ) : null}
    </CollapsibleHeaderProvider>
  );
}

describe("CollapsibleHeader bounded-viewport bounce regression (#255)", () => {
  it("stays collapsed when a bottom overshoot springs back to the max offset", () => {
    render(<BounceHarness />);
    const surface = screen.getByTestId("scroll-surface");
    // maxTop = 1600 - 600 = 1000
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 1600 });
    expectHeaderVisibility(false);

    scrollTo(surface, 700);
    expectHeaderVisibility(true);

    // 触底过冲：浏览器允许短暂的越界偏移，状态机必须把它钳制回 maxTop。
    scrollTo(surface, 1040);
    expectHeaderVisibility(true);

    // 系统橡皮筋回弹落底，负向差值不是“向上浏览”的意图。
    scrollTo(surface, 1000);
    expectHeaderVisibility(true);
  });

  it("stays collapsed while the collapsed header grows the viewport and the browser clamps the offset down", () => {
    // 冷却期是真实时间窗口：把时钟钉住，避免机器卡顿把 300ms 窗口跑过去导致偶发失败。
    const nowSpy = vi.spyOn(Date, "now").mockImplementation(() => 5_000_000);
    try {
      render(<BounceHarness />);
      const surface = screen.getByTestId("scroll-surface");
      stubGeometry(surface, { clientHeight: 600, scrollHeight: 1600 });
      expectHeaderVisibility(false);

      scrollTo(surface, 950);
      expectHeaderVisibility(true);

      // 页头收起释放高度：有界视口 600 -> 700，maxTop 从 1000 缩到 900。
      stubGeometry(surface, { clientHeight: 700, scrollHeight: 1600 });

      // 浏览器把越界的偏移钳制到新的底部，落在保护带内。
      scrollTo(surface, 900);
      expectHeaderVisibility(true);

      // 高度动画期间的后续帧继续被逐帧钳制下降，这些负向差值同样不能展开页头。
      scrollTo(surface, 880);
      expectHeaderVisibility(true);
      scrollTo(surface, 860);
      expectHeaderVisibility(true);
    } finally {
      nowSpy.mockRestore();
    }
  });

  it("never collapses when the scrollable range is too small to give back", () => {
    render(<BounceHarness />);
    const surface = screen.getByTestId("scroll-surface");
    // maxTop = 740 - 640 = 100，小于默认 minScrollableRange(128)
    stubGeometry(surface, { clientHeight: 640, scrollHeight: 740 });
    expectHeaderVisibility(false);

    scrollTo(surface, 90);
    expectHeaderVisibility(false);

    scrollTo(surface, 40);
    expectHeaderVisibility(false);

    scrollTo(surface, 95);
    expectHeaderVisibility(false);
  });

  it("expands only after leaving the bottom guard band and accumulating past the hysteresis threshold", () => {
    render(<BounceHarness layoutTransitionMs={0} />);
    const surface = screen.getByTestId("scroll-surface");
    // maxTop = 1000，保护带自 984 起
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 1600 });
    expectHeaderVisibility(false);

    scrollTo(surface, 700);
    expectHeaderVisibility(true);

    // 保护带内上下微动：只同步基线，绝不展开。
    scrollTo(surface, 990);
    expectHeaderVisibility(true);
    scrollTo(surface, 986);
    expectHeaderVisibility(true);
    scrollTo(surface, 990);
    expectHeaderVisibility(true);
    scrollTo(surface, 985);
    expectHeaderVisibility(true);

    // 离开保护带但同向累计只有 5px，低于 8px 阈值。
    scrollTo(surface, 980);
    expectHeaderVisibility(true);

    // 累计到 8px 才恢复展开。
    scrollTo(surface, 977);
    expectHeaderVisibility(false);
  });

  it("keeps the primary scroll state when a second surface sitting at the top receives scroll", () => {
    // 关掉冷却期：这条只验证容器切换的基线隔离，不能依赖真实时间的巧合。
    render(<BounceHarness surfaces={2} layoutTransitionMs={0} />);
    const primary = screen.getByTestId("scroll-surface");
    const secondary = screen.getByTestId("secondary-surface");
    stubGeometry(primary, { clientHeight: 600, scrollHeight: 1600 });
    stubGeometry(secondary, { clientHeight: 600, scrollHeight: 1200 });
    expectHeaderVisibility(false);

    scrollTo(primary, 700);
    expectHeaderVisibility(true);

    // 次级容器停在顶部：锚点换成它自己的 0，但可见性不得被误触。
    scrollTo(secondary, 0);
    expectHeaderVisibility(true);

    // 容器切回主容器后仍然可正常响应：首帧换锚点，随后累计向上滚动才展开。
    scrollTo(primary, 660);
    expectHeaderVisibility(true);
    scrollTo(primary, 620);
    expectHeaderVisibility(false);
  });
});

describe("CollapsibleHeader with RenderSafeScrollSurface integration", () => {
  it("automatically collapses header when nested RenderSafeScrollSurface scrolls down", () => {
    function Page() {
      return (
        <CollapsibleHeaderProvider topThreshold={10}>
          <div data-testid="bounded-route">
            <CollapsibleHeader>
              <header data-testid="header">My Page Title</header>
            </CollapsibleHeader>
            <main>
              {/* Nested deep inside components */}
              <div>
                <RenderSafeScrollSurface data-testid="scroll-surface">
                  <div style={{ height: 2000 }}>Long Content</div>
                </RenderSafeScrollSurface>
              </div>
            </main>
          </div>
        </CollapsibleHeaderProvider>
      );
    }

    render(<Page />);

    const headerShell =
      screen.getByTestId("header").parentElement?.parentElement;
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");

    const scrollSurface = screen.getByTestId("scroll-surface");

    // 1. Within topThreshold (<=10) -> stays expanded
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 8 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");

    // 2. Scroll down past topThreshold -> immediately collapses
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 25 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("true");

    // 3. Keep scrolling down -> stays collapsed
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 60 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("true");

    // 4. Scroll up (backward) -> immediately re-expands
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 45 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");

    // 5. Jump back to top (<=10) -> always expanded
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 0 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");
  });

  it("resets with a real scroll baseline so an upward nudge stays expanded", () => {
    function Page() {
      const collapsible = useCollapsibleHeader();
      return (
        <div data-testid="bounded-route">
          <CollapsibleHeader>
            <header data-testid="header">My Page Title</header>
          </CollapsibleHeader>
          <button onClick={() => collapsible?.reset(400)} type="button">
            reset
          </button>
          <RenderSafeScrollSurface data-testid="scroll-surface">
            <div style={{ height: 2000 }}>Long Content</div>
          </RenderSafeScrollSurface>
        </div>
      );
    }

    render(
      <CollapsibleHeaderProvider topThreshold={10}>
        <Page />
      </CollapsibleHeaderProvider>,
    );

    const headerShell =
      screen.getByTestId("header").parentElement?.parentElement;
    const scrollSurface = screen.getByTestId("scroll-surface");

    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 400 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("true");

    fireEvent.click(screen.getByRole("button", { name: "reset" }));
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");

    // 395 是从 400 向上回滚 5px，不能被当成向下滚动再次收起。
    act(() => {
      fireEvent.scroll(scrollSurface, { target: { scrollTop: 395 } });
    });
    expect(headerShell?.getAttribute("data-collapsed")).toBe("false");
  });
});
