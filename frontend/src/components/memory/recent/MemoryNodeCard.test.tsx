/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { TooltipProvider } from "../../ui/tooltip";
import type { Translator } from "../../../i18n/I18nProvider";
import type { AppShortcut, AppShortcutIconSvg } from "../../../types";
import type { RecentTreeNodeView } from "../../../types/memory";
import { MemoryNodeCard } from "./MemoryNodeCard";

afterEach(() => cleanup());

const t: Translator = (key) => key;

const customIcon: AppShortcutIconSvg = {
  paths: [{ d: "M0 0h24v24H0z" }],
  viewBox: "0 0 24 24",
};

function makeNode(sourceAgent: string | null): RecentTreeNodeView {
  return {
    id: "sess1234#T4",
    label: "未探索分支",
    parentId: null,
    recordedAt: "2026-11-13T09:30:00Z",
    sessionAvailable: true,
    sessionTitle: "Rewrite frontend around .state",
    sourceAgent,
    sourceSessionId: "session-uuid-1234",
    status: "unexplored",
    summary: "Add Date Rail timeline switch",
    turnIndex: 4,
  };
}

function renderCard(
  sourceAgent: string | null,
  appShortcuts: AppShortcut[] = [],
): string {
  return renderToStaticMarkup(
    <MemoryNodeCard
      appShortcuts={appShortcuts}
      node={makeNode(sourceAgent)}
      t={t}
    />,
  );
}

function makeShortcut(overrides: Partial<AppShortcut>): AppShortcut {
  return {
    accentColor: "#8c909f",
    appKind: "claude",
    displayIcon: "app:claude",
    enabled: true,
    profileId: "claude",
    profileName: "Claude",
    ...overrides,
  };
}

describe("MemoryNodeCard brand rendering", () => {
  it("renders canonical names for legacy brand aliases", () => {
    expect(renderCard("claude-code")).toContain('aria-label="Claude Code"');
    expect(renderCard("open-code")).toContain('aria-label="OpenCode"');
    expect(renderCard("gemini-web")).toContain('aria-label="Gemini"');
  });

  it("prefers a user AppShortcut custom SVG and accent color over the brand icon", () => {
    const html = renderCard("claude-code", [
      makeShortcut({ accentColor: "#123456", iconSvg: customIcon }),
    ]);

    expect(html).toContain("M0 0h24v24H0z");
    expect(html).not.toContain("M4.709 15.955");
    expect(html).toContain("color:#123456");
  });

  it("does not mount Tooltip DOM nodes until pointerenter or focus and drops expensive card glow shadow", () => {
    const html = renderCard("claude-code");
    expect(html).not.toContain(
      "shadow-[0_8px_24px_rgb(var(--theme-glow)/0.08)]",
    );

    render(
      <div data-testid="card-scroll-container">
        <TooltipProvider delayDuration={0}>
          <MemoryNodeCard
            appShortcuts={[]}
            node={makeNode("claude-code")}
            onNavigateSession={() => {}}
            onStatusChange={() => {}}
            t={t}
          />
        </TooltipProvider>
      </div>,
    );

    try {
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        0,
      );
      const dismissButton = screen.getByRole("button", {
        name: "memory.recent.action.dismiss: sess1234#T4",
      });
      fireEvent.focus(dismissButton);
      const tooltips = document.body.querySelectorAll('[role="tooltip"]');
      expect(tooltips.length).toBe(1);
      const tooltipId = tooltips[0]?.getAttribute("id");
      expect(tooltipId).toBeTruthy();
      expect(dismissButton.getAttribute("aria-describedby")).toBe(tooltipId);

      // Escape 按键立即关闭并卸载气泡
      fireEvent.keyDown(window, { key: "Escape" });
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        0,
      );
      expect(dismissButton.getAttribute("aria-describedby")).toBeNull();

      // 指针移入重新打开，window 与外层滚动容器捕获滚动均立即关闭防悬空
      fireEvent.pointerEnter(dismissButton);
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        1,
      );
      fireEvent.scroll(window);
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        0,
      );

      fireEvent.pointerEnter(dismissButton);
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        1,
      );
      fireEvent.scroll(screen.getByTestId("card-scroll-container"));
      expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(
        0,
      );
    } finally {
      cleanup();
    }
  });

  it("closes LazyTooltip automatically when an action button transitions into disabled updating state", () => {
    const node = makeNode("claude-code");
    const { rerender } = render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard
          appShortcuts={[]}
          node={node}
          onNavigateSession={() => {}}
          onStatusChange={() => {}}
          t={t}
          updating={false}
        />
      </TooltipProvider>,
    );

    const dismissButton = screen.getByRole("button", {
      name: "memory.recent.action.dismiss: sess1234#T4",
    });
    fireEvent.pointerEnter(dismissButton);
    expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(1);

    rerender(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard
          appShortcuts={[]}
          node={node}
          onNavigateSession={() => {}}
          onStatusChange={() => {}}
          t={t}
          updating={true}
        />
      </TooltipProvider>,
    );

    expect(document.body.querySelectorAll('[role="tooltip"]')).toHaveLength(0);
  });
});
