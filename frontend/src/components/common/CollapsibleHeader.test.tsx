// @vitest-environment jsdom

import { fireEvent, render, renderHook, screen } from "@testing-library/react";
import { act } from "react";
import { describe, expect, it, vi } from "vitest";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
  useCollapsibleHeader,
  useCollapsibleHeaderState,
} from "./CollapsibleHeader";

describe("useCollapsibleHeaderState", () => {
  it("initializes with visible true by default", () => {
    const { result } = renderHook(() => useCollapsibleHeaderState());
    expect(result.current.visible).toBe(true);
  });

  it("collapses when scrolling down past top threshold", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ topThreshold: 10 }),
    );

    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 50 },
      } as React.UIEvent<HTMLElement>);
    });

    expect(result.current.visible).toBe(false);
  });

  it("re-expands when scrolling up", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ topThreshold: 10 }),
    );

    // Scroll down to collapse
    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 60 },
      } as React.UIEvent<HTMLElement>);
    });
    expect(result.current.visible).toBe(false);

    // Scroll up -> immediately re-expands
    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 40 },
      } as React.UIEvent<HTMLElement>);
    });
    expect(result.current.visible).toBe(true);
  });

  it("forces visible when scrolled back to top threshold", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ topThreshold: 15 }),
    );

    // Scroll down to collapse
    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 100 },
      } as React.UIEvent<HTMLElement>);
    });
    expect(result.current.visible).toBe(false);

    // Jump/scroll back to top (e.g. 5px)
    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 5 },
      } as React.UIEvent<HTMLElement>);
    });
    expect(result.current.visible).toBe(true);
  });
});

describe("useCollapsibleHeaderState 滚到底部的回弹保护", () => {
  it("触底过冲后回落到 maxTop 时页头保持收起", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ layoutTransitionMs: 0 }),
    );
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
  it("可滚动余量小于 minScrollableRange 时既不折叠也不震荡", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ layoutTransitionMs: 0 }),
    );
    // maxTop = 710 - 600 = 110，落在旧默认 96 之上、新默认 minScrollableRange(128) 之内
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

  it("已收起但可滚动余量归零时自愈为展开", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({
        initialVisible: false,
        layoutTransitionMs: 0,
      }),
    );

    act(() => {
      result.current.onScroll({
        currentTarget: { scrollTop: 40, scrollHeight: 650, clientHeight: 600 },
      });
    });

    expect(result.current.visible).toBe(true);
  });
  it("收起后视口变高把可滚动余量压到守卫内时恢复展开而不是卡死", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ layoutTransitionMs: 300 }),
    );
    // 初始 maxTop = 800 - 600 = 200，可以正常收起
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
    // 余量守卫必须比冷却期先判定，否则这一帧被冷却吞掉，页头会永久卡在收起态
    expect(result.current.visible).toBe(true);

    // 余量依旧不足，继续滚动也不应再收起
    scroll(10);
    expect(result.current.visible).toBe(true);
  });

  it("冷却期内可滚动余量跌到守卫线以下时立即自愈展开", () => {
    const now = 3_000_000;
    const nowSpy = vi.spyOn(Date, "now").mockImplementation(() => now);

    try {
      const { result } = renderHook(() =>
        useCollapsibleHeaderState({ layoutTransitionMs: 300 }),
      );
      const surface = { scrollTop: 0, scrollHeight: 1700, clientHeight: 600 };
      const scroll = (scrollTop: number) => {
        surface.scrollTop = scrollTop;
        act(() => {
          result.current.onScroll({ currentTarget: surface });
        });
      };

      scroll(700);
      expect(result.current.visible).toBe(false);

      // 页头收起 → 视口 600 → 700，同时内容收缩到只比视口高 100（<= 守卫 128）
      surface.clientHeight = 700;
      surface.scrollHeight = 800;
      scroll(100);
      expect(result.current.visible).toBe(true);
    } finally {
      nowSpy.mockRestore();
    }
  });

  it("冷却期内内容收缩到装得下视口时自愈展开，不会卡在收起态", () => {
    const now = 4_000_000;
    const nowSpy = vi.spyOn(Date, "now").mockImplementation(() => now);

    try {
      const { result } = renderHook(() =>
        useCollapsibleHeaderState({ layoutTransitionMs: 300 }),
      );
      const surface = { scrollTop: 0, scrollHeight: 2000, clientHeight: 600 };
      const scroll = (scrollTop: number) => {
        surface.scrollTop = scrollTop;
        act(() => {
          result.current.onScroll({ currentTarget: surface });
        });
      };

      scroll(700);
      expect(result.current.visible).toBe(false);

      // 内容缩到一屏装得下：滚动余量归零、scrollTop 被浏览器钳到 0，不再有任何滚动事件
      surface.clientHeight = 700;
      surface.scrollHeight = 700;
      scroll(0);
      expect(result.current.visible).toBe(true);
    } finally {
      nowSpy.mockRestore();
    }
  });
});

describe("useCollapsibleHeaderState 同向累计滞回", () => {
  it("离开底部保护带后需累计超过 threshold 的向上滚动才展开", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ layoutTransitionMs: 0 }),
    );
    // maxTop = 2000 - 600 = 1400，保护带下沿 = 1400 - 16 = 1384
    const surface = { scrollTop: 0, scrollHeight: 2000, clientHeight: 600 };
    const scroll = (scrollTop: number) => {
      surface.scrollTop = scrollTop;
      act(() => {
        result.current.onScroll({ currentTarget: surface });
      });
    };

    scroll(700);
    expect(result.current.visible).toBe(false);

    // 在保护带内上下微动：只同步基线，不展开
    scroll(1400);
    expect(result.current.visible).toBe(false);
    scroll(1395);
    expect(result.current.visible).toBe(false);
    scroll(1390);
    expect(result.current.visible).toBe(false);

    // 刚离开保护带，累计 7px 未达默认 threshold(8)：仍保持收起
    scroll(1383);
    expect(result.current.visible).toBe(false);

    // 同向再滚 2px，累计超过阈值：展开
    scroll(1381);
    expect(result.current.visible).toBe(true);
  });
});

describe("useCollapsibleHeaderState 布局过渡防反馈", () => {
  it("收起页头导致视口变高、scrollTop 被钳制下降时不回弹展开", () => {
    let now = 1_000_000;
    const nowSpy = vi.spyOn(Date, "now").mockImplementation(() => now);

    try {
      const { result } = renderHook(() =>
        useCollapsibleHeaderState({ layoutTransitionMs: 300 }),
      );
      const surface = { scrollTop: 0, scrollHeight: 2000, clientHeight: 600 };
      const scroll = (scrollTop: number) => {
        surface.scrollTop = scrollTop;
        act(() => {
          result.current.onScroll({ currentTarget: surface });
        });
      };

      scroll(700);
      expect(result.current.visible).toBe(false);

      // 页头收起 → 有界视口 600 → 700 → maxTop 1400 → 1300 → scrollTop 被钳到 690
      surface.clientHeight = 700;
      scroll(690);
      expect(result.current.visible).toBe(false);

      // 冷却期内继续抖动，仍然只同步基线
      now += 100;
      scroll(688);
      expect(result.current.visible).toBe(false);

      // 冷却期结束后，真正的向上滚动立即展开
      now += 400;
      scroll(670);
      expect(result.current.visible).toBe(true);
    } finally {
      nowSpy.mockRestore();
    }
  });
});

describe("useCollapsibleHeaderState 滚动容器隔离", () => {
  it("切换到位于顶部的另一个滚动容器时不改变页头状态", () => {
    const { result } = renderHook(() =>
      useCollapsibleHeaderState({ layoutTransitionMs: 0 }),
    );
    // 容器隔离只对真实 DOM 元素生效，纯对象替身视为同一逻辑源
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
      // jsdom 无布局，直接赋值可能被忽略，这里显式覆盖只读几何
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

    // 侧栏位于顶部：只重置基线，不应把主列表的收起状态顶回展开
    act(() => {
      result.current.onScroll({ currentTarget: sidebar });
    });
    expect(result.current.visible).toBe(false);

    // 切回主容器：基线重新锚定在主容器当前位置
    act(() => {
      result.current.onScroll({ currentTarget: main });
    });
    expect(result.current.visible).toBe(false);

    // 主容器内真正向上滚动仍然有效
    scrollMain(690);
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
