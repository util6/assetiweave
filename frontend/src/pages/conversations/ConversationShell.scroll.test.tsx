/* @vitest-environment jsdom */

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RenderSafeScrollSurface } from "../../components/common/rendering/RenderSafeScrollSurface";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import { ConversationShell } from "./ConversationsPage";

afterEach(cleanup);

const t = (key: TranslationKey) => key;

function headerShell(): HTMLElement {
  const shell = document.querySelector<HTMLElement>(
    ".collapsible-header-shell",
  );
  if (!shell) {
    throw new Error("collapsible header shell not rendered");
  }
  return shell;
}

describe("ConversationShell scroll wiring", () => {
  it("ignores local scroll surfaces and applies Top-Pinned Reveal on the primary surface", () => {
    render(
      <I18nProvider>
        <ConversationShell onManualOpen={vi.fn()} t={t} title="Shell title">
          <RenderSafeScrollSurface data-testid="local-scroller">
            <div style={{ height: 2000 }}>Local overflow content</div>
          </RenderSafeScrollSurface>
          <RenderSafeScrollSurface data-testid="surface" scrollRole="primary">
            <div style={{ height: 2000 }}>Bounded surface content</div>
          </RenderSafeScrollSurface>
        </ConversationShell>
      </I18nProvider>,
    );

    expect(headerShell().dataset.collapsed).toBe("false");
    const root = headerShell().closest(".app-bounded-route") as HTMLElement;
    expect(root.getAttribute("data-collapsed-top-inset")).toBe("flush");
    expect(root.classList.contains("py-6")).toBe(false);
    expect(root.classList.contains("gap-0")).toBe(false);

    // 局部的次级溢出容器滚动不能驱动页头折叠。
    const localScroller = screen.getByTestId("local-scroller");
    act(() => {
      fireEvent.scroll(localScroller, { target: { scrollTop: 300 } });
    });
    expect(headerShell().dataset.collapsed).toBe("false");

    // 主滚动面下滑离开顶部阈值 -> 折叠
    const surface = screen.getByTestId("surface");
    act(() => {
      fireEvent.scroll(surface, { target: { scrollTop: 300 } });
    });
    expect(headerShell().dataset.collapsed).toBe("true");

    // 中段向上滚动 -> 依然保持折叠
    act(() => {
      fireEvent.scroll(surface, { target: { scrollTop: 120 } });
    });
    expect(headerShell().dataset.collapsed).toBe("true");

    // 回到顶部阈值内 -> 展开
    act(() => {
      fireEvent.scroll(surface, { target: { scrollTop: 5 } });
    });
    expect(headerShell().dataset.collapsed).toBe("false");
  });
});
