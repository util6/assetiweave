import { describe, expect, it } from "vitest";
import { appIdentityCatalog, resolveAppIdentity } from "./appIdentity";
import {
  hasIconSvgGeometry,
  normalizeSafeSvgViewBox,
  parseSafeSvg,
} from "./safeSvgAst";

describe("safeSvgAst", () => {
  it("保留非 path 几何图元，不再静默丢弃", () => {
    const icon = parseSafeSvg(
      '<svg viewBox="0 0 24 24"><rect x="1" y="1" width="4" height="4"/>' +
        '<circle cx="8" cy="8" r="2"/><path d="M1 1h1v1H1z"/></svg>',
    );

    expect(icon?.shapes?.map((shape) => shape.tag)).toEqual([
      "rect",
      "circle",
      "path",
    ]);
    expect(icon?.paths).toHaveLength(1);
    expect(icon?.viewBox).toBe("0 0 24 24");
  });

  it("只有非 path 图元时同样算作可渲染几何", () => {
    const icon = parseSafeSvg(
      '<svg viewBox="0 0 24 24"><line x1="0" y1="0" x2="4" y2="4"/></svg>',
    );

    expect(icon?.paths).toEqual([]);
    expect(hasIconSvgGeometry(icon)).toBe(true);
  });

  it("丢弃危险标签的整棵子树并剥离事件与外链属性", () => {
    const icon = parseSafeSvg(
      '<svg viewBox="0 0 24 24" onload="x()"><script><path d="M0 0"/></script>' +
        '<path d="M1 1h2v2H1z" onclick="y()" href="https://evil.example"/></svg>',
    );

    expect(icon?.shapes).toHaveLength(1);
    expect(icon?.shapes?.[0].attrs).toEqual({ d: "M1 1h2v2H1z" });
    expect(icon?.shapes?.[0].children).toEqual([]);
  });

  it("接受正浮点 viewBox 并拒绝非法视口", () => {
    expect(normalizeSafeSvgViewBox("0 0 23.5 23.5")).toBe("0 0 23.5 23.5");
    expect(normalizeSafeSvgViewBox("-1.5 -2.5 24.25 24.75")).toBe(
      "-1.5 -2.5 24.25 24.75",
    );
    expect(normalizeSafeSvgViewBox("0 0 0 24")).toBe("0 0 24 24");
    expect(normalizeSafeSvgViewBox("nonsense")).toBe("0 0 24 24");
    expect(normalizeSafeSvgViewBox(undefined)).toBe("0 0 24 24");
  });

  it("对同一份字符串做记忆化缓存", () => {
    const source = '<svg viewBox="0 0 24 24"><path d="M2 2h2v2H2z"/></svg>';
    expect(parseSafeSvg(source)).toBe(parseSafeSvg(source));
  });

  it("内置品牌注册表经安全解析后仍完整可渲染", () => {
    expect(appIdentityCatalog.length).toBeGreaterThan(0);
    for (const identity of appIdentityCatalog) {
      expect(hasIconSvgGeometry(identity.icon), identity.id).toBe(true);
      expect(identity.icon.paths.length, identity.id).toBeGreaterThan(0);
    }
    expect(resolveAppIdentity("claude-code")?.icon.viewBox).toBe("0 0 24 24");
  });
});
