/* @vitest-environment jsdom */

import { act, fireEvent, render, screen } from "@testing-library/react";
import type { RefObject } from "react";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
} from "../CollapsibleHeader";
import { RenderSafeScrollSurface } from "./RenderSafeScrollSurface";

describe("RenderSafeScrollSurface", () => {
  it("forwards the scroll element ref, defaults scrollRole to local, and preserves content", () => {
    const ref = { current: null } as RefObject<HTMLDivElement | null>;

    render(
      <RenderSafeScrollSurface className="custom-scroll-surface" ref={ref}>
        <span>scroll content</span>
      </RenderSafeScrollSurface>,
    );

    const element = screen.getByText("scroll content").parentElement;
    expect(element).toHaveProperty("dataset.renderSafeScrollSurface", "");
    expect(element).toHaveProperty("dataset.scrollRole", "local");
    expect(element?.className).toContain("render-safe-scroll-surface");
    expect(element?.className).toContain("custom-scroll-surface");
    expect(ref.current).toBe(element);
  });

  it("ignores scroll events on local surfaces and only binds active primary surfaces to CollapsibleHeader", () => {
    const { rerender } = render(
      <CollapsibleHeaderProvider>
        <CollapsibleHeader>
          <h1>Header</h1>
        </CollapsibleHeader>
        <RenderSafeScrollSurface data-testid="local-surface">
          <div>local</div>
        </RenderSafeScrollSurface>
        <RenderSafeScrollSurface
          active={false}
          data-testid="primary-surface"
          scrollRole="primary"
        >
          <div>primary</div>
        </RenderSafeScrollSurface>
      </CollapsibleHeaderProvider>,
    );

    const headerShell = screen
      .getByText("Header")
      .closest("[data-collapsed]") as HTMLElement;
    const localSurface = screen.getByTestId("local-surface");
    const primarySurface = screen.getByTestId("primary-surface");

    expect(localSurface.getAttribute("data-scroll-role")).toBe("local");
    expect(primarySurface.getAttribute("data-scroll-role")).toBe("primary");

    act(() => {
      fireEvent.scroll(localSurface, { target: { scrollTop: 200 } });
      fireEvent.scroll(primarySurface, { target: { scrollTop: 200 } });
    });
    expect(headerShell.getAttribute("data-collapsed")).toBe("false");

    // 激活处于 200px 的主滚动面时立即同步页头为收起态
    primarySurface.scrollTop = 200;
    rerender(
      <CollapsibleHeaderProvider>
        <CollapsibleHeader>
          <h1>Header</h1>
        </CollapsibleHeader>
        <RenderSafeScrollSurface data-testid="local-surface">
          <div>local</div>
        </RenderSafeScrollSurface>
        <RenderSafeScrollSurface
          active={true}
          data-testid="primary-surface"
          scrollRole="primary"
        >
          <div>primary</div>
        </RenderSafeScrollSurface>
      </CollapsibleHeaderProvider>,
    );
    expect(headerShell.getAttribute("data-collapsed")).toBe("true");
  });

  it("keeps the scroll surface and content rules opaque and isolated", () => {
    const cssPath = [
      resolve(process.cwd(), "frontend/src/styles/index.css"),
      resolve(process.cwd(), "src/styles/index.css"),
    ].find(existsSync);
    expect(cssPath).toBeTruthy();
    const css = readFileSync(cssPath!, "utf8");
    const surfaceRule =
      css.match(/\.render-safe-scroll-surface\s*\{([^}]+)\}/)?.[1] ?? "";
    const contentRule =
      css.match(/\.render-safe-scroll-content\s*\{([^}]+)\}/)?.[1] ?? "";

    expect(surfaceRule).toContain("background: rgb(var(--color-background))");
    expect(surfaceRule).toContain("isolation: isolate");
    expect(surfaceRule).toContain("contain: paint");
    expect(surfaceRule).not.toContain("backdrop-filter");
    expect(surfaceRule).not.toMatch(/\/\s*0\./);
    expect(contentRule).toContain("background: rgb(var(--color-background))");
    expect(contentRule).not.toContain("backdrop-filter");
    expect(contentRule).not.toMatch(/\/\s*0\./);
  });
});
