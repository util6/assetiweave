/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../store/brandIcons/brandIconStore";
import type { BrandIconEntry } from "../../types/brandIcons";
import { AppBrandBadge } from "./AppBrandBadge";

const STROKE_ICON =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">' +
  '<rect x="2.5" y="2.5" width="9" height="9" rx="2"/>' +
  '<circle cx="17" cy="17" r="4.5"/>' +
  '<line x1="3" y1="21" x2="21" y2="3"/>' +
  '<polygon points="1,2 3,4 5,6"/>' +
  "</svg>";

function entry(overrides: Partial<BrandIconEntry> = {}): BrandIconEntry {
  return {
    accentColor: "#0ea5e9",
    aliases: ["goose-acp"],
    brandKey: "goose",
    contentHash: "hash-1",
    customized: false,
    displayName: "Goose",
    legacyIcon: "G",
    source: "remote",
    sourceUrl: null,
    svgContent: STROKE_ICON,
    updatedAt: "2026-01-01T00:00:00Z",
    ...overrides,
  };
}

afterEach(() => {
  resetBrandIconRegistryForTests();
});

describe("AppBrandBadge 统一图标中心", () => {
  it("从图标中心读取多图元与 stroke 矢量并按品牌色着色", () => {
    publishBrandIconRegistry([entry()], "tenant-a");

    const html = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" className="size-10" tone="brand" />,
    );

    expect(html).toContain("<rect");
    expect(html).toContain("<circle");
    expect(html).toContain("<line");
    expect(html).toContain("<polygon");
    expect(html).toContain('stroke="currentColor"');
    expect(html).toContain('fill="none"');
    expect(html).toContain("color:#0ea5e9");
    expect(html).toContain("rounded-[22%]");
    expect(html).toContain("size-10");
    expect(html).not.toContain("dangerouslySetInnerHTML");
  });

  it("tone=theme 复用同一份矢量但按主题主色着色", () => {
    publishBrandIconRegistry([entry()], "tenant-a");

    const html = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" tone="theme" />,
    );

    expect(html).toContain("<rect");
    expect(html).toContain("text-primary");
    expect(html).not.toContain("#0ea5e9");
    expect(html).not.toContain("color:#0ea5e9");
  });

  it("通过别名命中图标中心条目", () => {
    publishBrandIconRegistry([entry()], "tenant-a");

    const html = renderToStaticMarkup(<AppBrandBadge appKind="goose-acp" />);

    expect(html).toContain("<circle");
    expect(html).toContain("color:#0ea5e9");
  });

  it("override 优先于图标中心，供设置页实时预览", () => {
    publishBrandIconRegistry([entry()], "tenant-a");

    const svgOverride = renderToStaticMarkup(
      <AppBrandBadge
        appKind="goose"
        override={{
          accentColor: "#123456",
          svgContent: '<svg viewBox="0 0 16 16"><path d="M7 7h2v2H7z"/></svg>',
        }}
      />,
    );
    expect(svgOverride).toContain('d="M7 7h2v2H7z"');
    expect(svgOverride).not.toContain("<rect");
    expect(svgOverride).toContain("color:#123456");

    const textOverride = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" override={{ displayIcon: "GO" }} />,
    );
    expect(textOverride).toContain(">GO<");
    expect(textOverride).not.toContain("<rect");
  });

  it("图标中心没有矢量时回落内置注册表与文字占位", () => {
    publishBrandIconRegistry(
      [entry({ aliases: [], brandKey: "goose", svgContent: "" })],
      "tenant-a",
    );

    const builtin = renderToStaticMarkup(<AppBrandBadge appKind="claude" />);
    expect(builtin).toContain("M4.709 15.955");

    const placeholder = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" displayName="Goose Agent" />,
    );
    expect(placeholder).toContain(">G<");
    expect(placeholder).not.toContain("Goose Agent");
  });

  it("租户级图标中心合并视图在覆盖与恢复默认时均优先于陈旧 AppShortcut", () => {
    const staleShortcut = {
      profileId: "goose",
      profileName: "Goose",
      appKind: "custom" as const,
      displayIcon: "app:goose",
      accentColor: "#999999",
      iconSvg: { paths: [{ d: "M1 1h2v2H1z" }], viewBox: "0 0 24 24" },
      enabled: true,
    };

    // L1 租户自定义覆盖胜过陈旧 shortcut
    publishBrandIconRegistry(
      [
        entry({
          customized: true,
          source: "user",
          accentColor: "#123456",
          svgContent:
            '<svg viewBox="0 0 24 24"><path d="M5 5h14v14H5z"/></svg>',
        }),
      ],
      "default",
    );
    const customHtml = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" shortcut={staleShortcut} />,
    );
    expect(customHtml).toContain("M5 5h14v14H5z");
    expect(customHtml).not.toContain("M1 1h2v2H1z");
    expect(customHtml).toContain("color:#123456");

    // 恢复默认（customized: false，仍在同一租户下）同样不受陈旧 shortcut 遮蔽
    publishBrandIconRegistry(
      [entry({ customized: false, source: "builtin" })],
      "default",
    );
    const resetHtml = renderToStaticMarkup(
      <AppBrandBadge appKind="goose" shortcut={staleShortcut} />,
    );
    expect(resetHtml).toContain("<rect");
    expect(resetHtml).not.toContain("M1 1h2v2H1z");
    expect(resetHtml).toContain("color:#0ea5e9");
  });
});
