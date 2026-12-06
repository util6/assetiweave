// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { act, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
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

function BounceHarness({ hasSecondary = false }: { hasSecondary?: boolean }) {
  return (
    <CollapsibleHeaderProvider>
      <CollapsibleHeader>
        <h1 data-testid="header">{HEADER_TITLE}</h1>
      </CollapsibleHeader>
      <RenderSafeScrollSurface
        data-testid="scroll-surface"
        scrollRole="primary"
      >
        <div style={{ height: 2000 }}>Long Content</div>
      </RenderSafeScrollSurface>
      {hasSecondary ? (
        <RenderSafeScrollSurface data-testid="secondary-surface">
          <div style={{ height: 1200 }}>Secondary Content</div>
        </RenderSafeScrollSurface>
      ) : null}
    </CollapsibleHeaderProvider>
  );
}

describe("CollapsibleHeader Top-Pinned Reveal & bounce regression", () => {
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

    // 系统橡皮筋回弹落底，依然保持折叠。
    scrollTo(surface, 1000);
    expectHeaderVisibility(true);
  });

  it("stays collapsed while the collapsed header grows the viewport and the browser clamps the offset down", () => {
    render(<BounceHarness />);
    const surface = screen.getByTestId("scroll-surface");
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 1600 });
    expectHeaderVisibility(false);

    scrollTo(surface, 950);
    expectHeaderVisibility(true);

    // 页头收起释放高度：有界视口 600 -> 700，maxTop 从 1000 缩到 900。
    stubGeometry(surface, { clientHeight: 700, scrollHeight: 1600 });

    scrollTo(surface, 900);
    expectHeaderVisibility(true);

    scrollTo(surface, 880);
    expectHeaderVisibility(true);
    scrollTo(surface, 860);
    expectHeaderVisibility(true);
  });

  it("stays collapsed when scrolling up mid-list and only expands within topThreshold", () => {
    render(<BounceHarness />);
    const surface = screen.getByTestId("scroll-surface");
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 2000 });
    expectHeaderVisibility(false);

    scrollTo(surface, 900);
    expectHeaderVisibility(true);

    // 中段或较大幅度上滚一律保持折叠，不打断阅读视口
    scrollTo(surface, 600);
    expectHeaderVisibility(true);
    scrollTo(surface, 50);
    expectHeaderVisibility(true);

    // 仅回到 topThreshold (10px) 以内才重新展开
    scrollTo(surface, 10);
    expectHeaderVisibility(false);
  });

  it("never collapses when the scrollable range is too small and self-heals when range shrinks", () => {
    render(<BounceHarness />);
    const surface = screen.getByTestId("scroll-surface");
    // maxTop = 740 - 640 = 100，小于默认 minScrollableRange(128)
    stubGeometry(surface, { clientHeight: 640, scrollHeight: 740 });
    expectHeaderVisibility(false);

    scrollTo(surface, 90);
    expectHeaderVisibility(false);

    scrollTo(surface, 40);
    expectHeaderVisibility(false);

    // 扩充列表后允许折叠
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 1600 });
    scrollTo(surface, 500);
    expectHeaderVisibility(true);

    // 筛选缩短列表到余量 <= 128：自愈恢复展开
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 700 });
    scrollTo(surface, 100);
    expectHeaderVisibility(false);
  });

  it("ignores local secondary scroll surfaces even when sitting at scrollTop 0", () => {
    render(<BounceHarness hasSecondary />);
    const primary = screen.getByTestId("scroll-surface");
    const secondary = screen.getByTestId("secondary-surface");
    stubGeometry(primary, { clientHeight: 600, scrollHeight: 1600 });
    stubGeometry(secondary, { clientHeight: 600, scrollHeight: 1200 });
    expectHeaderVisibility(false);

    scrollTo(primary, 700);
    expectHeaderVisibility(true);

    // 次级容器（默认 scrollRole="local"）在顶部或中部滚动，绝不改变页头状态
    scrollTo(secondary, 0);
    expectHeaderVisibility(true);
    scrollTo(secondary, 300);
    expectHeaderVisibility(true);

    // 主容器仍在中部上滚时依然保持折叠，回到顶部才恢复展开
    scrollTo(primary, 400);
    expectHeaderVisibility(true);
    scrollTo(primary, 5);
    expectHeaderVisibility(false);
  });

  it("syncs header visibility when switching active primary scroll surfaces", () => {
    function DualPrimaryHarness() {
      const [activeView, setActiveView] = useState<"a" | "b">("a");
      return (
        <CollapsibleHeaderProvider topThreshold={10}>
          <CollapsibleHeader>
            <h1 data-testid="header">{HEADER_TITLE}</h1>
          </CollapsibleHeader>
          <button type="button" onClick={() => setActiveView("a")}>
            view-a
          </button>
          <button type="button" onClick={() => setActiveView("b")}>
            view-b
          </button>
          <RenderSafeScrollSurface
            active={activeView === "a"}
            data-testid="surface-a"
            scrollRole="primary"
          >
            <div style={{ height: 2000 }}>View A</div>
          </RenderSafeScrollSurface>
          <RenderSafeScrollSurface
            active={activeView === "b"}
            data-testid="surface-b"
            scrollRole="primary"
          >
            <div style={{ height: 2000 }}>View B</div>
          </RenderSafeScrollSurface>
        </CollapsibleHeaderProvider>
      );
    }

    render(<DualPrimaryHarness />);
    const surfaceA = screen.getByTestId("surface-a");
    const surfaceB = screen.getByTestId("surface-b");
    stubGeometry(surfaceA, { clientHeight: 600, scrollHeight: 2000 });
    stubGeometry(surfaceB, { clientHeight: 600, scrollHeight: 2000 });

    // 在视图 A 向下滚动收起页头
    scrollTo(surfaceA, 500);
    expectHeaderVisibility(true);

    // 切换到位于顶部的视图 B：自动展开页头
    fireEvent.click(screen.getByRole("button", { name: "view-b" }));
    expectHeaderVisibility(false);

    // 隐藏状态下视图 A 的滚动事件不应干扰视图 B
    scrollTo(surfaceA, 600);
    expectHeaderVisibility(false);

    // 切回已滚动到 600 的保活视图 A：自动恢复折叠态
    fireEvent.click(screen.getByRole("button", { name: "view-a" }));
    expectHeaderVisibility(true);
  });

  it("self-heals collapsed header without scroll events when content shrinks or primary surface unmounts", () => {
    function DynamicPrimaryHarness() {
      const [mode, setMode] = useState<"long" | "short" | "empty">("long");
      return (
        <CollapsibleHeaderProvider topThreshold={10}>
          <CollapsibleHeader>
            <h1 data-testid="header">{HEADER_TITLE}</h1>
          </CollapsibleHeader>
          <button onClick={() => setMode("short")} type="button">
            shrink
          </button>
          <button onClick={() => setMode("empty")} type="button">
            unmount-primary
          </button>
          <button onClick={() => setMode("long")} type="button">
            restore-long
          </button>
          {mode !== "empty" ? (
            <RenderSafeScrollSurface
              data-testid="dynamic-surface"
              scrollRole="primary"
            >
              <div style={{ height: mode === "long" ? 2000 : 700 }}>
                {mode}
              </div>
            </RenderSafeScrollSurface>
          ) : (
            <div data-testid="empty-state">No results</div>
          )}
        </CollapsibleHeaderProvider>
      );
    }

    render(<DynamicPrimaryHarness />);
    const surface = screen.getByTestId("dynamic-surface");
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 2000 });

    // 滚到 scrollTop=50 收起页头
    scrollTo(surface, 50);
    expectHeaderVisibility(true);

    // 筛选后列表高度缩短至 700（maxTop = 100 <= 128），即使浏览器未派发 scroll 事件也必须在提交后自愈展开
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 700 });
    fireEvent.click(screen.getByRole("button", { name: "shrink" }));
    expectHeaderVisibility(false);

    // 恢复长列表并再次折叠页头
    stubGeometry(surface, { clientHeight: 600, scrollHeight: 2000 });
    fireEvent.click(screen.getByRole("button", { name: "restore-long" }));
    scrollTo(surface, 500);
    expectHeaderVisibility(true);

    // 当活跃主滚动面因空状态/错误态/加载态卸载时，自动自愈展开页头，绝不永久锁死隐藏
    fireEvent.click(screen.getByRole("button", { name: "unmount-primary" }));
    expect(screen.getByTestId("empty-state")).toBeTruthy();
    expectHeaderVisibility(false);
  });
});
