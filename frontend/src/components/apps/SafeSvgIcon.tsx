import {
  createElement,
  useMemo,
  type CSSProperties,
  type ReactNode,
} from "react";
import {
  hasIconSvgGeometry,
  normalizeSafeSvgPaint,
  normalizeSafeSvgViewBox,
  parseSafeSvg,
  safeSvgAttributeProp,
} from "../../config/safeSvgAst";
import type { AppShortcutIconShape, AppShortcutIconSvg } from "../../types";

/**
 * 安全 React SVG AST 渲染器（工单 391）。
 *
 * 消毒后的 SVG 字符串被解析并记忆化缓存为受控 React 节点树，逐个渲染白名单
 * 几何图元。**零 `dangerouslySetInnerHTML`**：危险标签与属性在解析阶段就被丢弃，
 * 永远不会进入 DOM。
 */

export interface SafeSvgIconProps {
  className?: string;
  /** 历史 `{ viewBox, paths }` 结构或完整 AST。 */
  icon?: AppShortcutIconSvg | null;
  /** 消毒后的标准 SVG 字符串。 */
  source?: string | null;
  style?: CSSProperties;
  /** 显式覆盖视口；缺省用图标自带 `viewBox`，非法时回落 `0 0 24 24`。 */
  viewBox?: string;
}

export function SafeSvgIcon({
  className,
  icon,
  source,
  style,
  viewBox,
}: SafeSvgIconProps) {
  const resolved = useMemo(
    () => (source ? parseSafeSvg(source) : (icon ?? null)),
    [icon, source],
  );

  if (!hasIconSvgGeometry(resolved)) return null;

  const { fill, ...rootProps } = toReactProps(resolved.rootAttrs ?? {});

  return (
    <svg
      aria-hidden="true"
      className={className}
      fill={fill ?? "currentColor"}
      style={style}
      viewBox={viewBox ?? normalizeSafeSvgViewBox(resolved.viewBox)}
      {...rootProps}
    >
      {renderShapes(
        resolved.shapes?.length ? resolved.shapes : legacyShapes(resolved),
      )}
    </svg>
  );
}

/** 历史 `{ viewBox, paths }` 结构没有 `shapes`，这里即时补一份等价节点树。 */
function legacyShapes(icon: AppShortcutIconSvg): AppShortcutIconShape[] {
  return icon.paths.map((path) => {
    const attrs: Record<string, string> = { d: path.d };
    if (path.clipRule) attrs["clip-rule"] = path.clipRule;
    if (path.fillRule) attrs["fill-rule"] = path.fillRule;
    return { attrs, children: [], tag: "path" as const };
  });
}

function renderShapes(shapes: readonly AppShortcutIconShape[]): ReactNode[] {
  return shapes.map((shape, index) => {
    const children = shape.children.length
      ? renderShapes(shape.children)
      : undefined;
    return createElement(
      shape.tag,
      { key: `${shape.tag}-${index}`, ...toReactProps(shape.attrs) },
      children,
    );
  });
}

/** 白名单属性映射：未知属性丢弃，`fill`/`stroke` 归一为 `currentColor`。 */
function toReactProps(attrs: Record<string, string>): Record<string, string> {
  const props: Record<string, string> = {};
  for (const [name, value] of Object.entries(attrs)) {
    const prop = safeSvgAttributeProp(name);
    if (!prop) continue;
    props[prop] =
      prop === "fill" || prop === "stroke"
        ? normalizeSafeSvgPaint(value)
        : value;
  }
  return props;
}
