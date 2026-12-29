/* @vitest-environment jsdom */

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { memoryZh } from "../../../i18n/resources/zh/memory";
import { useNotificationStore } from "../../../store/notifications/notificationStore";
import { useMemoryUiStore } from "../../../store/ui/memoryUiStore";
import { TooltipProvider } from "../../ui/tooltip";
import type { Translator } from "../../../i18n/I18nProvider";
import { builtinBrandIconSeed } from "../../../store/brandIcons/brandIconSeed";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../../store/brandIcons/brandIconStore";
import type { RecentTreeNodeView } from "../../../types/memory";
import { MemoryNodeCard } from "./MemoryNodeCard";

afterEach(() => {
  cleanup();
  useNotificationStore.getState().clear();
  useMemoryUiStore.getState().reset();
  resetBrandIconRegistryForTests();
  vi.unstubAllGlobals();
});

const t: Translator = (key) => key;
const zhT: Translator = (key, vars) => {
  let value = (memoryZh as Record<string, string>)[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      value = value.split(`{{${k}}}`).join(String(v));
    }
  }
  return value;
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

function renderCard(sourceAgent: string | null): string {
  return renderToStaticMarkup(
    <MemoryNodeCard node={makeNode(sourceAgent)} t={t} />,
  );
}

describe("MemoryNodeCard brand rendering", () => {
  it("renders canonical names for legacy brand aliases", () => {
    expect(renderCard("claude-code")).toContain('aria-label="Claude Code"');
    expect(renderCard("open-code")).toContain('aria-label="OpenCode"');
    expect(renderCard("gemini-web")).toContain('aria-label="Gemini"');
  });

  it("renders user icon-center custom SVG and accent color over builtin brand icon", () => {
    publishBrandIconRegistry(
      builtinBrandIconSeed().map((entry) =>
        entry.brandKey === "claude"
          ? {
              ...entry,
              accentColor: "#123456",
              svgContent:
                '<svg viewBox="0 0 24 24"><path d="M0 0h24v24H0z"/></svg>',
              source: "user",
              customized: true,
            }
          : entry,
      ),
    );
    const html = renderCard("claude-code");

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

describe("MemoryNodeCard resume context & kind badge", () => {
  it("renders kind badge, 3-item resume block, and copies resume prompt for unexplored nodes", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });

    const node: RecentTreeNodeView = {
      ...makeNode("codex"),
      kind: "task",
      context: "先修好了 IPC 大小写不一致。",
      todo: {
        whyPending: "还差卡片展示与单测。",
        nextStep: "跑完 vitest 后提交 T06。",
        verdict: "unverified",
      },
    };

    render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard
          node={node}
          projectPath="/Users/demo/assetiweave"
          projectTitle="AssetIWeave"
          t={zhT}
          topicName="Memory M1"
        />
      </TooltipProvider>,
    );

    expect(screen.getByTestId("node-kind-badge").textContent).toBe("任务");
    const resumeBlock = screen.getByTestId("node-resume-block");
    expect(resumeBlock.textContent).toContain("先修好了 IPC 大小写不一致。");
    expect(resumeBlock.textContent).toContain("还差卡片展示与单测。");
    expect(resumeBlock.textContent).toContain("跑完 vitest 后提交 T06。");

    fireEvent.click(screen.getByTestId("copy-resume-prompt-btn"));

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledTimes(1);
    });
    const copied = writeText.mock.calls[0]?.[0] as string;
    expect(copied).toContain("AssetIWeave (/Users/demo/assetiweave)");
    expect(copied).toContain("Memory M1");
    expect(copied).toContain("先修好了 IPC 大小写不一致。");
    expect(copied).toContain(
      "`aiwc conversation outline sess1234 --layer outline`",
    );
    expect(useNotificationStore.getState().notifications[0]?.messageKey).toBe(
      "memory.recent.resumePromptCopied",
    );
  });

  it("hides todo block and copy resume button for completed and dismissed nodes while showing resolved meta", () => {
    const longDetail = "这是一段很长的背景记录。".repeat(25);
    for (const status of ["completed", "dismissed"] as const) {
      cleanup();
      useMemoryUiStore.getState().reset();
      const node: RecentTreeNodeView = {
        ...makeNode("claude"),
        status,
        kind: "decision",
        detail: longDetail,
        statusReason: "已经在 #580 收口",
        resolvedBySessionId: "sess9999",
        todo: {
          whyPending: "SHOULD_NOT_APPEAR",
          nextStep: "SHOULD_NOT_APPEAR_NEXT",
          verdict: "actionable",
        },
      };

      render(
        <TooltipProvider delayDuration={0}>
          <MemoryNodeCard node={node} t={zhT} />
        </TooltipProvider>,
      );

      expect(screen.queryByTestId("node-resume-block")).toBeNull();
      expect(screen.queryByTestId("copy-resume-prompt-btn")).toBeNull();
      expect(screen.queryByText("SHOULD_NOT_APPEAR")).toBeNull();
      const resolvedMeta = screen.getByTestId("node-resolved-meta");
      expect(resolvedMeta.textContent).toContain("已经在 #580 收口");
      expect(resolvedMeta.textContent).toContain("sess9999");

      const detailToggle = screen.getByRole("button", { name: "详情" });
      expect(detailToggle.getAttribute("aria-expanded")).toBe("false");
      fireEvent.click(detailToggle);
      expect(detailToggle.getAttribute("aria-expanded")).toBe("true");
      expect(resolvedMeta.textContent).toContain(longDetail);
    }
  });

  it("renders legacy nodes without kind badge, resume block, or resolved meta", () => {
    render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard node={makeNode("claude")} t={zhT} />
      </TooltipProvider>,
    );

    expect(screen.queryByTestId("node-kind-badge")).toBeNull();
    expect(screen.queryByTestId("node-resume-block")).toBeNull();
    expect(screen.queryByTestId("node-resolved-meta")).toBeNull();
  });

  it("persists expanded detail state across unmount/remount via memoryUiStore and resets cleanly", () => {
    const longDetail = "持久化展开详情验证内容。".repeat(25);
    const node: RecentTreeNodeView = {
      ...makeNode("claude"),
      id: "persist#T9",
      status: "completed",
      detail: longDetail,
    };

    const { unmount } = render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard node={node} t={zhT} />
      </TooltipProvider>,
    );

    const toggle = screen.getByRole("button", { name: "详情" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    unmount();

    // Remounting simulates virtualized row re-entry.
    render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard node={node} t={zhT} />
      </TooltipProvider>,
    );
    expect(
      screen.getByRole("button", { name: "详情" }).getAttribute("aria-expanded"),
    ).toBe("true");

    cleanup();
    useMemoryUiStore.getState().reset();
    render(
      <TooltipProvider delayDuration={0}>
        <MemoryNodeCard node={node} t={zhT} />
      </TooltipProvider>,
    );
    expect(
      screen.getByRole("button", { name: "详情" }).getAttribute("aria-expanded"),
    ).toBe("false");
  });
});
