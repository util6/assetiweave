import { renderToStaticMarkup } from "react-dom/server";
import type { ComponentProps, ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../../i18n/I18nProvider";
import type { HeaderTabItem, RailMenuItem } from "../../../router/types";
import { SideRail } from "./SideRail";

const headerTabs: HeaderTabItem[] = [
  { id: "skills", label: "Skills", assetKind: "skill", enabled: true },
  { id: "mcp", label: "MCP", assetKind: "mcp", enabled: true },
  { id: "memory", label: "Memory", enabled: true },
];

const railItems: RailMenuItem[] = [
  {
    id: "logs",
    label: "Logs",
    icon: "file-text",
    scope: "global",
    enabled: true,
    position: "secondary",
  },
  {
    id: "settings",
    label: "Settings",
    icon: "settings",
    scope: "settings",
    enabled: true,
    position: "secondary",
  },
];

describe("SideRail", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", {
      getItem: () => "zh",
      setItem: vi.fn(),
    });
    vi.stubGlobal("navigator", { language: "zh-CN" });
  });

  it("starts in collapsed mode with an explicit expand control", () => {
    const html = renderSideRail(false);

    expect(html).toContain('data-expanded="false"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain("展开侧边栏");
    expect(html).not.toContain("data-side-rail-label");
  });

  it("renders navigation labels when expanded", () => {
    const html = renderSideRail(true);

    expect(html).toContain('data-expanded="true"');
    expect(html).toContain('aria-expanded="true"');
    expect(html).toContain("收起侧边栏");
    expect(html).toContain("data-side-rail-label");
    expect(html).toContain(">技能<");
    expect(html).toContain(">日志<");
  });

  it("uses the brain icon for the independent Memory module", () => {
    const html = renderSideRail(true);

    expect(html).toContain("lucide-brain");
  });

  it("uses distinct icons and overflow protection for AI Providers and AI Capabilities", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SideRail
          activeHeaderTabId="ai-capabilities"
          activeId="catalog"
          expanded={true}
          headerTabs={[
            ...headerTabs,
            {
              id: "ai-providers",
              label: "AI 接入",
              labels: { zh: "AI 接入", en: "AI Providers" },
              enabled: true,
            },
            {
              id: "ai-capabilities",
              label: "AI 能力",
              labels: { zh: "AI 能力", en: "AI Capabilities" },
              enabled: true,
            },
          ]}
          items={railItems}
          onExpandedChange={vi.fn()}
          onHeaderTabSelect={vi.fn()}
          onItemSelect={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(html).toContain("lucide-plug");
    expect(html).toContain("lucide-cpu");
    expect(html).toContain("overflow-y-auto");
    expect(html).toContain(">AI 接入<");
    expect(html).toContain(">AI 能力<");
  });

  it("turns the collapsed brand icon into a regular intro button", () => {
    const html = renderSideRail(false, {
      ariaLabel: "查看当前版本功能介绍",
      label: "AssetIWeave",
      onClick: vi.fn(),
      tone: "neutral",
    });

    expect(html).toContain('aria-label="查看当前版本功能介绍"');
    expect(html).toContain('type="button"');
    expect(html.indexOf('aria-label="查看当前版本功能介绍"')).toBeLessThan(
      html.indexOf("展开侧边栏"),
    );
  });

  it("turns the expanded brand text into a regular intro button", () => {
    const html = renderSideRail(true, {
      ariaLabel: "查看当前版本功能介绍",
      label: "AssetIWeave",
      onClick: vi.fn(),
      tone: "neutral",
    });

    expect(html).toContain(">AssetIWeave<");
    expect(html).toContain('aria-label="查看当前版本功能介绍"');
    expect(html.indexOf("AssetIWeave")).toBeLessThan(html.indexOf(">技能<"));
  });

  it("turns the collapsed brand icon into an update button when an update is available", () => {
    const html = renderSideRail(false, {
      ariaLabel: "发现新版本 v0.2.0",
      label: "发现新版本 v0.2.0",
      onClick: vi.fn(),
      tone: "update",
    });

    expect(html).toContain('aria-label="发现新版本 v0.2.0"');
    expect(html).toContain('type="button"');
    expect(html.indexOf('aria-label="发现新版本 v0.2.0"')).toBeLessThan(
      html.indexOf("展开侧边栏"),
    );
  });

  it("turns the expanded brand text into an update button when an update is available", () => {
    const html = renderSideRail(true, {
      ariaLabel: "发现新版本 v0.2.0",
      label: "发现新版本 v0.2.0",
      onClick: vi.fn(),
      tone: "update",
    });

    expect(html).toContain(">发现新版本 v0.2.0<");
    expect(html).toContain('aria-label="发现新版本 v0.2.0"');
    expect(html.indexOf("发现新版本 v0.2.0")).toBeLessThan(
      html.indexOf(">技能<"),
    );
  });

  it("renders a primary action above the brand identity", () => {
    const html = renderSideRail(
      false,
      undefined,
      <button type="button">Tenants</button>,
    );
    const actionIndex = html.indexOf(">Tenants<");

    expect(actionIndex).toBeLessThan(html.indexOf('title="AssetIWeave"'));
    expect(actionIndex).toBeLessThan(html.indexOf("展开侧边栏"));
    expect(actionIndex).toBeLessThan(html.indexOf('aria-label="技能"'));
  });

  it("renders badge on secondary rail items when provided", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SideRail
          activeHeaderTabId="skills"
          activeId="logs"
          badges={{
            logs: <span data-testid="logs-badge">3</span>,
          }}
          expanded={true}
          headerTabs={headerTabs}
          items={railItems}
          onExpandedChange={vi.fn()}
          onHeaderTabSelect={vi.fn()}
          onItemSelect={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(html).toContain('data-testid="logs-badge"');
    expect(html).toContain(">3<");
  });
});

function renderSideRail(
  expanded: boolean,
  brandAction?: ComponentProps<typeof SideRail>["brandAction"],
  primaryAction?: ReactNode,
) {
  return renderToStaticMarkup(
    <I18nProvider>
      <SideRail
        activeHeaderTabId="skills"
        activeId="logs"
        brandAction={brandAction}
        expanded={expanded}
        headerTabs={headerTabs}
        items={railItems}
        onExpandedChange={vi.fn()}
        onHeaderTabSelect={vi.fn()}
        onItemSelect={vi.fn()}
        primaryAction={primaryAction}
      />
    </I18nProvider>,
  );
}
