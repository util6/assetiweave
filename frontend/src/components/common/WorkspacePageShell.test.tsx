// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { act, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { RenderSafeScrollSurface } from "./rendering/RenderSafeScrollSurface";
import { WorkspacePageShell, WorkspaceToolbarSlot } from "./WorkspacePageShell";

afterEach(cleanup);

function stubGeometry(
  element: HTMLElement,
  geometry: { clientHeight: number; scrollHeight: number },
) {
  Object.defineProperty(element, "clientHeight", {
    configurable: true,
    value: geometry.clientHeight,
  });
  Object.defineProperty(element, "scrollHeight", {
    configurable: true,
    value: geometry.scrollHeight,
  });
}

function scrollTo(element: HTMLElement, scrollTop: number) {
  act(() => {
    element.scrollTop = scrollTop;
    fireEvent.scroll(element, { target: { scrollTop } });
  });
}

describe("WorkspacePageShell", () => {
  it("renders a bounded route root, keeps toolbar outside collapse, and follows Top-Pinned Reveal on primary surface", () => {
    render(
      <WorkspacePageShell
        header={<h1>Workspace Title</h1>}
        toolbar={<div data-testid="fixed-toolbar">Toolbar Controls</div>}
      >
        <div className="flex min-h-0 flex-1 gap-4">
          <RenderSafeScrollSurface data-testid="local-nav">
            <div style={{ height: 1000 }}>Sidebar</div>
          </RenderSafeScrollSurface>
          <RenderSafeScrollSurface
            className="min-h-0 flex-1"
            data-testid="primary-content"
            scrollRole="primary"
          >
            <div style={{ height: 2000 }}>Main List</div>
          </RenderSafeScrollSurface>
        </div>
      </WorkspacePageShell>,
    );

    const root = screen
      .getByRole("heading", { name: "Workspace Title" })
      .closest(".app-bounded-route");
    expect(root).toBeTruthy();

    const headerShell = screen
      .getByRole("heading", { name: "Workspace Title" })
      .closest("[data-collapsed]") as HTMLElement;
    expect(headerShell.getAttribute("data-collapsed")).toBe("false");

    const toolbar = screen.getByTestId("fixed-toolbar");
    expect(toolbar.closest("[data-collapsed]")).toBeNull();

    const localNav = screen.getByTestId("local-nav");
    const primary = screen.getByTestId("primary-content");
    stubGeometry(localNav, { clientHeight: 560, scrollHeight: 1200 });
    stubGeometry(primary, { clientHeight: 560, scrollHeight: 2000 });

    // 滚动局部侧栏不影响页头
    scrollTo(localNav, 400);
    expect(headerShell.getAttribute("data-collapsed")).toBe("false");

    // 主滚动面下滑离开顶部阈值 -> 页头收起，toolbar 不受影响
    scrollTo(primary, 900);
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");
    expect(toolbar.closest("[aria-hidden='true']")).toBeNull();

    // 在中段向上滚动 -> 保持折叠
    scrollTo(primary, 600);
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");
    scrollTo(primary, 50);
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");

    // 侧栏即使在顶部滚动也不改变页头
    scrollTo(localNav, 0);
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");

    // 回到顶部阈值以内 -> 页头恢复展开
    scrollTo(primary, 5);
    expect(headerShell.getAttribute("data-collapsed")).toBe("false");
  });

  it("supports non-collapsible headers via collapsible={false}", () => {
    render(
      <WorkspacePageShell
        collapsible={false}
        header={<h1>Static Header</h1>}
        toolbar={<div>Toolbar</div>}
      >
        <RenderSafeScrollSurface
          className="min-h-0 flex-1"
          data-testid="primary-content"
          scrollRole="primary"
        >
          <div style={{ height: 2000 }}>Main</div>
        </RenderSafeScrollSurface>
      </WorkspacePageShell>,
    );

    const heading = screen.getByRole("heading", { name: "Static Header" });
    expect(heading.closest("[data-collapsed]")).toBeNull();

    const primary = screen.getByTestId("primary-content");
    stubGeometry(primary, { clientHeight: 560, scrollHeight: 2000 });
    scrollTo(primary, 600);
    expect(screen.getByRole("heading", { name: "Static Header" })).toBeTruthy();
  });

  it("syncs header visibility when active primary view toggles inside WorkspacePageShell", () => {
    function SwitchHarness() {
      const [view, setView] = useState<"browser" | "detail">("browser");
      return (
        <WorkspacePageShell
          header={<h1>Shell Header</h1>}
          toolbar={
            <button
              onClick={() =>
                setView((curr) => (curr === "browser" ? "detail" : "browser"))
              }
              type="button"
            >
              toggle
            </button>
          }
        >
          <RenderSafeScrollSurface
            active={view === "browser"}
            data-testid="browser-surface"
            scrollRole="primary"
          >
            <div style={{ height: 2000 }}>Browser</div>
          </RenderSafeScrollSurface>
          {view === "detail" ? (
            <RenderSafeScrollSurface
              active={true}
              data-testid="detail-surface"
              scrollRole="primary"
            >
              <div style={{ height: 2000 }}>Detail</div>
            </RenderSafeScrollSurface>
          ) : null}
        </WorkspacePageShell>
      );
    }

    render(<SwitchHarness />);
    const headerShell = screen
      .getByRole("heading", { name: "Shell Header" })
      .closest("[data-collapsed]") as HTMLElement;
    const browserSurface = screen.getByTestId("browser-surface");
    stubGeometry(browserSurface, { clientHeight: 560, scrollHeight: 2000 });

    scrollTo(browserSurface, 500);
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");

    // 切到位于 top=0 的详情视图：自动展开页头
    fireEvent.click(screen.getByRole("button", { name: "toggle" }));
    expect(headerShell.getAttribute("data-collapsed")).toBe("false");

    // 切回仍停在 scrollTop=500 的保活列表视图：自动同步为折叠态
    fireEvent.click(screen.getByRole("button", { name: "toggle" }));
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");
  });

  it("projects WorkspaceToolbarSlot into data-workspace-toolbar inside shell and falls back inline standalone", () => {
    const { unmount } = render(
      <WorkspacePageShell header={<h1>Slotted Workspace</h1>}>
        <WorkspaceToolbarSlot>
          <div data-testid="slotted-toolbar">Child Subview Toolbar</div>
        </WorkspaceToolbarSlot>
        <RenderSafeScrollSurface
          data-testid="slotted-primary"
          scrollRole="primary"
        >
          <div style={{ height: 2000 }}>Content</div>
        </RenderSafeScrollSurface>
      </WorkspacePageShell>,
    );

    const slotted = screen.getByTestId("slotted-toolbar");
    const host = slotted.closest("[data-workspace-toolbar]");
    expect(host).toBeTruthy();
    expect(slotted.closest("[data-collapsed]")).toBeNull();

    const primary = screen.getByTestId("slotted-primary");
    stubGeometry(primary, { clientHeight: 560, scrollHeight: 2000 });
    scrollTo(primary, 600);
    expect(slotted.closest("[aria-hidden='true']")).toBeNull();

    unmount();

    // 独立单测环境下脱离壳层挂载时回退为内联渲染
    render(
      <WorkspaceToolbarSlot>
        <div data-testid="standalone-toolbar">Standalone Toolbar</div>
      </WorkspaceToolbarSlot>,
    );
    expect(screen.getByTestId("standalone-toolbar")).toBeTruthy();
  });

  it("moves collapsible header vertical spacing inside the collapse track for flush mode", () => {
    render(
      <WorkspacePageShell
        header={<h1>Flush Workspace</h1>}
        toolbar={<div data-testid="flush-toolbar">Toolbar</div>}
      >
        <div>Content</div>
      </WorkspacePageShell>,
    );

    const heading = screen.getByRole("heading", { name: "Flush Workspace" });
    const root = heading.closest(".app-bounded-route") as HTMLElement;
    const headerShell = heading.closest("[data-collapsed]") as HTMLElement;
    const toolbarHost = screen
      .getByTestId("flush-toolbar")
      .closest("[data-workspace-toolbar]") as HTMLElement;
    const paddingWrapper = heading.parentElement as HTMLElement;

    expect(root.getAttribute("data-collapsed-top-inset")).toBe("flush");
    expect(root.classList.contains("gap-[var(--app-section-gap)]")).toBe(false);
    expect(root.classList.contains("py-[var(--app-page-y)]")).toBe(false);
    expect(root.classList.contains("pt-[var(--app-page-y)]")).toBe(false);
    expect(root.classList.contains("pt-[3px]")).toBe(false);
    expect(root.classList.contains("pb-[var(--app-page-y)]")).toBe(true);

    expect(headerShell.contains(paddingWrapper)).toBe(true);
    expect(paddingWrapper.classList.contains("pt-[var(--app-page-y)]")).toBe(
      true,
    );
    expect(
      paddingWrapper.classList.contains("pb-[var(--app-section-gap)]"),
    ).toBe(true);
    expect(toolbarHost.classList.contains("mb-[var(--app-section-gap)]")).toBe(
      true,
    );
    expect(toolbarHost.classList.contains("empty:hidden")).toBe(true);
  });

  it("reserves a 3px hairline inset above floating workspaces when collapsed", () => {
    render(
      <WorkspacePageShell
        collapsedTopInset="hairline"
        header={<h1>Hairline Workspace</h1>}
      >
        <div>Content</div>
      </WorkspacePageShell>,
    );

    const heading = screen.getByRole("heading", { name: "Hairline Workspace" });
    const root = heading.closest(".app-bounded-route") as HTMLElement;
    const paddingWrapper = heading.parentElement as HTMLElement;

    expect(root.getAttribute("data-collapsed-top-inset")).toBe("hairline");
    expect(root.classList.contains("pt-[3px]")).toBe(true);
    expect(
      paddingWrapper.classList.contains("pt-[calc(var(--app-page-y)_-_3px)]"),
    ).toBe(true);
    expect(
      paddingWrapper.classList.contains("pb-[var(--app-section-gap)]"),
    ).toBe(true);
  });

  it("keeps outer top padding and omits data-collapsed-top-inset when header is static or absent", () => {
    const { unmount } = render(
      <WorkspacePageShell collapsible={false} header={<h1>Pinned Header</h1>}>
        <div>Content</div>
      </WorkspacePageShell>,
    );

    const pinnedHeading = screen.getByRole("heading", {
      name: "Pinned Header",
    });
    const pinnedRoot = pinnedHeading.closest(
      ".app-bounded-route",
    ) as HTMLElement;
    expect(pinnedRoot.hasAttribute("data-collapsed-top-inset")).toBe(false);
    expect(pinnedRoot.classList.contains("pt-[var(--app-page-y)]")).toBe(true);
    expect(
      pinnedHeading.parentElement?.classList.contains(
        "pb-[var(--app-section-gap)]",
      ),
    ).toBe(true);

    unmount();

    const { container } = render(
      <WorkspacePageShell>
        <div>Headerless Content</div>
      </WorkspacePageShell>,
    );
    const headerlessRoot = container.querySelector(
      ".app-bounded-route",
    ) as HTMLElement;
    expect(headerlessRoot.hasAttribute("data-collapsed-top-inset")).toBe(false);
    expect(headerlessRoot.classList.contains("pt-[var(--app-page-y)]")).toBe(
      true,
    );
  });
});
