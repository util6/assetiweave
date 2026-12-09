/* @vitest-environment jsdom */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { AppShortcutIconSvg } from "../../types";
import { SafeSvgIcon } from "./SafeSvgIcon";

const MULTI_PRIMITIVE_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#ff0000" stroke-width="2">' +
  '<rect x="1.5" y="2.25" width="10" height="8" rx="1.5"/>' +
  '<circle cx="12" cy="12" r="3.5"/>' +
  '<line x1="0" y1="0" x2="24" y2="24"/>' +
  '<polygon points="1,2 3,4 5,6"/>' +
  '<polyline points="7,8 9,10"/>' +
  '<ellipse cx="6" cy="6" rx="4" ry="2"/>' +
  '<g transform="translate(1 2)"><path d="M1 1h2v2H1z" fill-rule="evenodd"/></g>' +
  "</svg>";

describe("SafeSvgIcon", () => {
  it("renders every whitelisted geometric primitive from a sanitized SVG string", () => {
    const html = renderToStaticMarkup(
      <SafeSvgIcon className="size-4" source={MULTI_PRIMITIVE_SVG} />,
    );

    expect(html).toContain("<rect");
    expect(html).toContain("<circle");
    expect(html).toContain("<line");
    expect(html).toContain("<polygon");
    expect(html).toContain("<polyline");
    expect(html).toContain("<ellipse");
    expect(html).toContain("<path");
    expect(html).toContain('d="M1 1h2v2H1z"');
    expect(html).toContain('viewBox="0 0 24 24"');
  });

  it("normalizes non-none fill and stroke to currentColor and keeps none", () => {
    const html = renderToStaticMarkup(
      <SafeSvgIcon source={MULTI_PRIMITIVE_SVG} />,
    );

    expect(html).toContain('stroke="currentColor"');
    expect(html).toContain('fill="none"');
    expect(html).toContain('stroke-width="2"');
    expect(html).not.toContain("#ff0000");
  });

  it("keeps a float viewBox and honors an explicit override", () => {
    const floatSource =
      '<svg viewBox="0 0 23.5 23.5"><path d="M0 0h1v1H0z"/></svg>';
    expect(
      renderToStaticMarkup(<SafeSvgIcon source={floatSource} />),
    ).toContain('viewBox="0 0 23.5 23.5"');
    expect(
      renderToStaticMarkup(
        <SafeSvgIcon source={floatSource} viewBox="0 0 16 16" />,
      ),
    ).toContain('viewBox="0 0 16 16"');
  });

  it("drops unsafe tags and attributes instead of injecting them", () => {
    const hostile =
      '<svg viewBox="0 0 24 24" onload="alert(1)">' +
      "<script>alert(1)</script>" +
      '<foreignObject><path d="M9 9h1v1H9z"/></foreignObject>' +
      '<image href="https://evil.example/x.png"/>' +
      "<style>*{color:red}</style>" +
      '<text x="1" y="1">hi</text>' +
      '<a href="https://evil.example"><path d="M5 5h1v1H5z"/></a>' +
      '<path d="M1 1h2v2H1z" onclick="alert(2)" style="fill:red"/>' +
      "</svg>";

    const html = renderToStaticMarkup(<SafeSvgIcon source={hostile} />);

    expect(html).not.toContain("script");
    expect(html).not.toContain("foreignObject");
    expect(html).not.toContain("<image");
    expect(html).not.toContain("<style");
    expect(html).not.toContain("<text");
    expect(html).not.toContain("onload");
    expect(html).not.toContain("onclick");
    expect(html).not.toContain("dangerouslySetInnerHTML");
    expect(html).not.toContain("alert(");
    expect(html).not.toContain("https://evil.example");
    expect(html).toContain('d="M1 1h2v2H1z"');
    // 子树随被丢弃的宿主标签一起消失
    expect(html).not.toContain("M9 9h1v1H9z");
    expect(html).not.toContain("M5 5h1v1H5z");
  });

  it("still renders the historical { viewBox, paths } structure", () => {
    const legacy: AppShortcutIconSvg = {
      paths: [
        { d: "M0 0h24v24H0z", fillRule: "evenodd" },
        { d: "M4 4h2v2H4z", clipRule: "nonzero" },
      ],
      viewBox: "0 0 24 24",
    };

    const html = renderToStaticMarkup(<SafeSvgIcon icon={legacy} />);

    expect(html).toContain('d="M0 0h24v24H0z"');
    expect(html).toContain('fill-rule="evenodd"');
    expect(html).toContain('clip-rule="nonzero"');
    expect(html).toContain('viewBox="0 0 24 24"');
  });

  it("renders nothing for empty or unparseable sources", () => {
    expect(renderToStaticMarkup(<SafeSvgIcon source="" />)).toBe("");
    expect(renderToStaticMarkup(<SafeSvgIcon source="<div/>" />)).toBe("");
    expect(renderToStaticMarkup(<SafeSvgIcon icon={null} />)).toBe("");
  });
});
