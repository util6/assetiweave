// @vitest-environment jsdom

import { fireEvent, render, renderHook, screen } from "@testing-library/react";
import { act } from "react";
import { describe, expect, it } from "vitest";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
  useCollapsibleHeader,
  useCollapsibleHeaderState,
} from "./CollapsibleHeader";

describe("useCollapsibleHeaderState (Top-Pinned Reveal)", () => {
  it("initializes with visible true by default", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    expect(result.current.visible).toBe(true);
  });

  it("collapses when scrolling down past topThreshold and collapseThreshold", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ collapseThreshold: 8, topThreshold: 10 }),
    );

    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 50 },
      });
    });

    expect(result.current.visible).toBe(false);
  });

  it("stays collapsed when scrolling up anywhere outside topThreshold", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ collapseThreshold: 8, topThreshold: 10 }),
    );
    const surface = { scrollTop: 0, scrollHeight: 2000, clientHeight: 600 };
    const scroll = (scrollTop: number) => {
      surface.scrollTop = scrollTop;
      act(() => {
        result.current.onScroll({ currentTarget: surface });
      });
    };

    scroll(900);
    expect(result.current.visible).toBe(false);

    scroll(600);
    expect(result.current.visible).toBe(false);

    scroll(50);
    expect(result.current.visible).toBe(false);

    // Just outside topThreshold (11 > 10): still collapsed
    scroll(11);
    expect(result.current.visible).toBe(false);

    // Reaches topThreshold (<= 10): immediately reveals
    scroll(10);
    expect(result.current.visible).toBe(true);
  });

  it("lowers anchor when nudging up while still expanded outside topThreshold", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ collapseThreshold: 8, topThreshold: 10 }),
    );

    // Sync to a position just outside topThreshold while still visible=true via setVisible
    act(() => {
      result.current.onScroll({ currentTarget: { scrollTop: 30 } });
    });
    expect(result.current.visible).toBe(false);

    act(() => {
      result.current.setVisible(true);
    });

    // Nudge up from 30 -> 20 while visible=true: updates anchor to 20, stays visible
    act(() => {
      result.current.onScroll({ currentTarget: { scrollTop: 20 } });
    });
    expect(result.current.visible).toBe(true);

    // Scroll down 6px (< collapseThreshold 8): stays visible
    act(() => {
      result.current.onScroll({ currentTarget: { scrollTop: 26 } });
    });
    expect(result.current.visible).toBe(true);

    // Scroll down 9px from anchor 20 (>= collapseThreshold 8): collapses
    act(() => {
      result.current.onScroll({ currentTarget: { scrollTop: 29 } });
    });
    expect(result.current.visible).toBe(false);
  });

  it("syncScrollSource aligns visibility and anchor to the target geometry", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ collapseThreshold: 8, topThreshold: 10 }),
    );

    const scrolledSurface = {
      scrollTop: 400,
      scrollHeight: 2000,
      clientHeight: 600,
    };
    act(() => {
      result.current.syncScrollSource(scrolledSurface);
    });
    expect(result.current.visible).toBe(false);

    const topSurface = {
      scrollTop: 5,
      scrollHeight: 2000,
      clientHeight: 600,
    };
    act(() => {
      result.current.syncScrollSource(topSurface);
    });
    expect(result.current.visible).toBe(true);

    const shortSurface = {
      scrollTop: 80,
      scrollHeight: 700,
      clientHeight: 600,
    };
    act(() => {
      result.current.syncScrollSource(scrolledSurface);
    });
    expect(result.current.visible).toBe(false);

    // Short surface (maxTop 100 <= minScrollableRange 128) forces visible=true
    act(() => {
      result.current.syncScrollSource(shortSurface);
    });
    expect(result.current.visible).toBe(true);
  });
});

describe("useCollapsibleHeaderState 滚到底部的回弹保护", () => {
  it("触底过冲后回落到 maxTop 时页头保持收起", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    // maxTop = 1600 - 600 = 1000
    const surface = { scrollTop: 0, scrollHeight: 1600, clientHeight: 600 };
    const scroll = (scrollTop: number) => {
      surface.scrollTop = scrollTop;
      act(() => {
        result.current.onScroll({ currentTarget: surface });
      });
    };

    scroll(500);
    expect(result.current.visible).toBe(false);

    scroll(1000);
    expect(result.current.visible).toBe(false);

    // 触控板过冲：rawTop 超过 maxTop
    scroll(1040);
    expect(result.current.visible).toBe(false);

    // 回弹落回 maxTop
    scroll(1000);
    expect(result.current.visible).toBe(false);
  });
});

describe("useCollapsibleHeaderState 可滚动余量守卫", () => {
  it("可滚动余量小于等于 minScrollableRange 时既不折叠也不震荡", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    // maxTop = 710 - 600 = 110，落在默认 minScrollableRange(128) 之内
    const surface = { scrollTop: 0, scrollHeight: 710, clientHeight: 600 };
    const scroll = (scrollTop: number) => {
      surface.scrollTop = scrollTop;
      act(() => {
        result.current.onScroll({ currentTarget: surface });
      });
    };

    scroll(20);
    expect(result.current.visible).toBe(true);

    scroll(30);
    expect(result.current.visible).toBe(true);

    scroll(20);
    expect(result.current.visible).toBe(true);

    scroll(50);
    expect(result.current.visible).toBe(true);
  });

  it("已收起但可滚动余量跌破守卫线或归零时立即自愈为展开", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ initialVisible: false }),
    );

    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 40, scrollHeight: 650, clientHeight: 600 },
      });
    });

    expect(result.current.visible).toBe(true);
  });

  it("收起后视口变高或内容筛选缩短把可滚动余量压到守卫内时自愈展开", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    const surface = { scrollTop: 0, scrollHeight: 800, clientHeight: 600 };
    const scroll = (scrollTop: number) => {
      surface.scrollTop = scrollTop;
      act(() => {
        result.current.onScroll({ currentTarget: surface });
      });
    };

    scroll(150);
    expect(result.current.visible).toBe(false);

    // 收起页头 → 视口 600 → 780 → maxTop 归到 20（≤ minScrollableRange）→ scrollTop 被钳到 20
    surface.clientHeight = 780;
    scroll(20);
    expect(result.current.visible).toBe(true);

    // 余量依旧不足，继续滚动也不应再收起
    scroll(10);
    expect(result.current.visible).toBe(true);
  });
});

describe("useCollapsibleHeaderState 滚动容器隔离", () => {
  it("切换到位于顶部的另一个滚动容器时不改变页头状态", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    const main = document.createElement("div");
    Object.defineProperty(main, "scrollHeight", {
      configurable: true,
      value: 2000,
    });
    Object.defineProperty(main, "clientHeight", {
      configurable: true,
      value: 600,
    });
    const sidebar = document.createElement("div");
    Object.defineProperty(sidebar, "scrollHeight", {
      configurable: true,
      value: 900,
    });
    Object.defineProperty(sidebar, "clientHeight", {
      configurable: true,
      value: 300,
    });
    const scrollMain = (scrollTop: number) => {
      Object.defineProperty(main, "scrollTop", {
        configurable: true,
        value: scrollTop,
      });
      act(() => {
        result.current.onScroll({ currentTarget: main });
      });
    };

    scrollMain(700);
    expect(result.current.visible).toBe(false);

    // 侧栏位于顶部：直接上报 onScroll 也不得把主列表的收起状态顶回展开
    act(() => {
      result.current.onScroll({ currentTarget: sidebar });
    });
    expect(result.current.visible).toBe(false);

    // 切回主容器在中段向上滚动：依然保持收起，直到回到 topThreshold 内
    scrollMain(690);
    expect(result.current.visible).toBe(false);

    scrollMain(5);
    expect(result.current.visible).toBe(true);
  });
});

describe("CollapsibleHeader component", () => {
  it("renders children with proper data-collapsed attribute", () => {
    const { rerender } = render(
      <CollapsibleHeader visible={true}>
        <div>Header Content</div>
      </CollapsibleHeader>,
    );

    const header =
      screen.getByText("Header Content").parentElement?.parentElement;
    expect(header?.getAttribute("data-collapsed")).toBe("false");
    expect(header?.getAttribute("aria-hidden")).toBe("false");

    rerender(
      <CollapsibleHeader visible={false}>
        <div>Header Content</div>
      </CollapsibleHeader>,
    );

    expect(header?.getAttribute("data-collapsed")).toBe("true");
    expect(header?.getAttribute("aria-hidden")).toBe("true");
  });

  it("integrates with CollapsibleHeaderProvider context", () => {
    function TestConsumer() {
      const { onScroll } = useCollapsibleHeader()!;
      return (
        <div>
          <CollapsibleHeader>
            <h1>Managed Title</h1>
          </CollapsibleHeader>
          <div data-testid="scroll-area" onScroll={onScroll} />
        </div>
      );
    }

    render(
      <CollapsibleHeaderProvider topThreshold={10}>
        <TestConsumer />
      </CollapsibleHeaderProvider>,
    );

    const titleElement =
      screen.getByText("Managed Title").parentElement?.parentElement;
    expect(titleElement?.getAttribute("data-collapsed")).toBe("false");

    const scrollArea = screen.getByTestId("scroll-area");
    act(() => {
      fireEvent.scroll(scrollArea, { target: { scrollTop: 80 } });
    });

    expect(titleElement?.getAttribute("data-collapsed")).toBe("true");
  });
});
