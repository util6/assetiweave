// @vitest-environment jsdom
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { createRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Badge } from "./Badge";

const indexCssPath = (() => {
  const fromFrontend = resolve(process.cwd(), "src/styles/index.css");
  return existsSync(fromFrontend)
    ? fromFrontend
    : resolve(process.cwd(), "frontend/src/styles/index.css");
})();

describe("Badge", () => {
  it("defaults to xs micro-pill with neutral hairline styling and no uppercase bold bloat", () => {
    const html = renderToStaticMarkup(<Badge>已探活确认</Badge>);

    expect(html).toContain('data-badge-size="xs"');
    expect(html).toContain("ui-badge");
    expect(html).toContain("ui-badge-xs");
    expect(html).toContain("ui-badge-tone-neutral");
    expect(html).toContain("rounded-full");
    expect(html).toContain("normal-case");
    expect(html).toContain("font-medium");
    expect(html).not.toContain("uppercase");
    expect(html).not.toContain("font-bold");
    expect(html).not.toContain("ui-badge-emphasis-subtle");
  });

  it("supports all size tiers, semantic tones, and subtle emphasis", () => {
    const sizes = ["xs", "sm", "md", "auto"] as const;
    const tones = [
      "neutral",
      "primary",
      "create",
      "update",
      "conflict",
      "remove",
    ] as const;

    for (const size of sizes) {
      const html = renderToStaticMarkup(<Badge size={size}>tag</Badge>);
      expect(html).toContain(`data-badge-size="${size}"`);
      expect(html).toContain(`ui-badge-${size}`);
    }

    for (const tone of tones) {
      const html = renderToStaticMarkup(<Badge tone={tone}>tag</Badge>);
      expect(html).toContain(`ui-badge-tone-${tone}`);
    }

    const subtle = renderToStaticMarkup(
      <Badge emphasis="subtle" tone="neutral">
        key
      </Badge>,
    );
    expect(subtle).toContain("ui-badge-emphasis-subtle");
  });

  it("forwards ref and lets utility classes override default casing", () => {
    const ref = createRef<HTMLSpanElement>();
    render(
      <Badge className="font-mono uppercase" ref={ref} size="sm" tone="update">
        api
      </Badge>,
    );

    expect(ref.current).toBeInstanceOf(HTMLSpanElement);
    expect(ref.current?.className).toContain("font-mono");
    expect(ref.current?.className).toContain("uppercase");
    expect(ref.current?.className).not.toContain("normal-case");
  });

  it("encodes ceiling-wins CSS sizing formulas, configurable floors, and SVG icon constraints", () => {
    const css = readFileSync(indexCssPath, "utf8");

    expect(css).toContain("--badge-min-font: 10px;");
    expect(css).toContain("--badge-min-height: 15.5px;");
    expect(css).toContain("--badge-anchor-lh:");
    expect(css).toMatch(
      /\.ui-badge\s*>\s*svg\s*\{[\s\S]*?width:\s*1\.05em;[\s\S]*?height:\s*1\.05em;[\s\S]*?flex-shrink:\s*0;/,
    );
    expect(css).toMatch(
      /\.ui-badge-xs\s*\{[\s\S]*?height:\s*min\(16px,\s*max\(var\(--badge-min-height,\s*15\.5px\),\s*16px\)\);/,
    );
    expect(css).toMatch(
      /\.ui-badge-sm\s*\{[\s\S]*?height:\s*min\(18px,\s*max\(var\(--badge-min-height,\s*15\.5px\),\s*18px\)\);/,
    );
    expect(css).toMatch(
      /\.ui-badge-md\s*\{[\s\S]*?height:\s*min\(20px,\s*max\(var\(--badge-min-height,\s*15\.5px\),\s*20px\)\);/,
    );
    expect(css).toMatch(
      /\.ui-badge-auto\s*\{[\s\S]*?height:\s*min\(\s*var\(--badge-anchor-lh,\s*20px\),\s*20px,\s*max\(var\(--badge-min-height,\s*15\.5px\),\s*1\.52em\)\s*\);/,
    );
  });
});
