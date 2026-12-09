import type {
  AppShortcutIconPath,
  AppShortcutIconShape,
  AppShortcutIconSvg,
} from "../types";

/**
 * 安全 SVG AST 解析器（#391）。
 *
 * 后端消毒器是唯一入库门禁；这里是前端纵深防御的第二道：
 * - 只保留白名单几何标签，其余标签连同其子树整体丢弃；
 * - 只保留白名单属性，`on*` / `href` / `style` / `class` 等一律剥离；
 * - 解析结果被记忆化缓存，渲染层用受控 React 节点树输出，
 *   **绝不**使用 `dangerouslySetInnerHTML`。
 *
 * 实现刻意不依赖 `DOMParser`：品牌注册表在模块加载期解析，必须在
 * 无 DOM 环境（SSR / 纯 node 测试）下同样可用。
 */

/** 白名单几何标签。 */
export const SAFE_SVG_TAGS = [
  "svg",
  "g",
  "path",
  "circle",
  "rect",
  "line",
  "polygon",
  "polyline",
  "ellipse",
] as const;

export type SafeSvgTag = (typeof SAFE_SVG_TAGS)[number];

const SAFE_SVG_TAG_SET: ReadonlySet<string> = new Set(SAFE_SVG_TAGS);

/** 永远不进入 AST 的属性（事件、外部引用、内联样式、标识符）。 */
const DROPPED_ATTRIBUTE_PATTERN = /^(?:on[a-z]*|style|class|id|href)$/i;

const DROPPED_ATTRIBUTE_NAMES: ReadonlySet<string> = new Set([
  "xlink:href",
  "xmlns",
  "xmlns:xlink",
]);

/** 允许渲染的 SVG 属性 → React prop 名。 */
const ATTRIBUTE_PROPS: Readonly<Record<string, string>> = {
  "clip-rule": "clipRule",
  "fill-rule": "fillRule",
  "stroke-dasharray": "strokeDasharray",
  "stroke-dashoffset": "strokeDashoffset",
  "stroke-linecap": "strokeLinecap",
  "stroke-linejoin": "strokeLinejoin",
  "stroke-miterlimit": "strokeMiterlimit",
  "stroke-width": "strokeWidth",
  cx: "cx",
  cy: "cy",
  d: "d",
  fill: "fill",
  height: "height",
  opacity: "opacity",
  points: "points",
  r: "r",
  rx: "rx",
  ry: "ry",
  stroke: "stroke",
  transform: "transform",
  viewBox: "viewBox",
  width: "width",
  x: "x",
  x1: "x1",
  x2: "x2",
  y: "y",
  y1: "y1",
  y2: "y2",
};

const DEFAULT_VIEW_BOX = "0 0 24 24";

/** 根 `<svg>` 允许下发的呈现属性（描边风格必须随根节点保留）。 */
const ROOT_PRESENTATION_ATTRIBUTES = [
  "clip-rule",
  "fill",
  "fill-rule",
  "opacity",
  "stroke",
  "stroke-dasharray",
  "stroke-dashoffset",
  "stroke-linecap",
  "stroke-linejoin",
  "stroke-miterlimit",
  "stroke-width",
] as const;
const TAG_PATTERN =
  /<\/?([a-zA-Z][a-zA-Z0-9:_-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>/g;

const ATTRIBUTE_PATTERN =
  /([a-zA-Z_:][a-zA-Z0-9_.:-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))/g;

const VIEW_BOX_PATTERN =
  /^\s*(-?\d*\.?\d+(?:e[-+]?\d+)?)[\s,]+(-?\d*\.?\d+(?:e[-+]?\d+)?)[\s,]+(\d*\.?\d+(?:e[-+]?\d+)?)[\s,]+(\d*\.?\d+(?:e[-+]?\d+)?)\s*$/i;

/** 解析结果缓存：同一份消毒后的 SVG 字符串只解析一次。 */
const PARSE_CACHE = new Map<string, AppShortcutIconSvg | null>();

const PARSE_CACHE_LIMIT = 512;

interface Frame {
  node: ParentRef | null;
  tag: string;
}

interface ParentRef {
  attrs: Record<string, string>;
  children: AppShortcutIconShape[];
}

/** 把消毒后的 SVG 字符串解析成受控 AST；非法或无几何内容时返回 `null`。 */
export function parseSafeSvg(
  source: string | null | undefined,
): AppShortcutIconSvg | null {
  if (!source) return null;
  const cached = PARSE_CACHE.get(source);
  if (cached !== undefined) return cached;

  const parsed = parseSafeSvgUncached(source);
  if (PARSE_CACHE.size >= PARSE_CACHE_LIMIT) PARSE_CACHE.clear();
  PARSE_CACHE.set(source, parsed);
  return parsed;
}

/** 历史 `{ viewBox, paths }` 结构是否含有可渲染几何。 */
export function hasIconSvgGeometry(
  icon: AppShortcutIconSvg | null | undefined,
): icon is AppShortcutIconSvg {
  if (!icon) return false;
  return Boolean(icon.shapes?.length || icon.paths.length);
}

/** 白名单属性名 → React prop 名；不在白名单内返回 `null`。 */
export function safeSvgAttributeProp(name: string): string | null {
  return ATTRIBUTE_PROPS[name] ?? null;
}

/** 非 `none` 的 `fill` / `stroke` 一律归一为 `currentColor`。 */
export function normalizeSafeSvgPaint(value: string): string {
  return value.trim().toLowerCase() === "none" ? "none" : "currentColor";
}

/** 接受正浮点 `viewBox`，宽高必须为正；非法值回落默认视口。 */
export function normalizeSafeSvgViewBox(value: string | undefined): string {
  if (!value) return DEFAULT_VIEW_BOX;
  const match = VIEW_BOX_PATTERN.exec(value);
  if (!match) return DEFAULT_VIEW_BOX;
  const width = Number(match[3]);
  const height = Number(match[4]);
  if (!Number.isFinite(width) || !Number.isFinite(height)) {
    return DEFAULT_VIEW_BOX;
  }
  if (width <= 0 || height <= 0) return DEFAULT_VIEW_BOX;
  return value.trim();
}

function parseSafeSvgUncached(source: string): AppShortcutIconSvg | null {
  const cleaned = source
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/<!\[CDATA\[[\s\S]*?\]\]>/g, "")
    .replace(/<\?[\s\S]*?\?>/g, "")
    .replace(/<!DOCTYPE[\s\S]*?>/gi, "");

  const stack: Frame[] = [];
  let root: ParentRef | null = null;
  let rootSeen = false;

  TAG_PATTERN.lastIndex = 0;
  let match: RegExpExecArray | null = TAG_PATTERN.exec(cleaned);
  while (match !== null) {
    const raw = match[0];
    const tag = match[1].toLowerCase();
    const attributeText = match[2] ?? "";

    if (raw.startsWith("</")) {
      for (let index = stack.length - 1; index >= 0; index -= 1) {
        if (stack[index].tag === tag) {
          stack.length = index;
          break;
        }
      }
      match = TAG_PATTERN.exec(cleaned);
      continue;
    }

    const selfClosing = /\/\s*$/.test(attributeText);
    const pushSkip = () => {
      if (!selfClosing) stack.push({ node: null, tag });
    };

    if (!SAFE_SVG_TAG_SET.has(tag)) {
      pushSkip();
    } else if (tag === "svg") {
      if (rootSeen) {
        pushSkip();
      } else {
        rootSeen = true;
        root = { attrs: readAttributes(attributeText), children: [] };
        if (!selfClosing) stack.push({ node: root, tag });
      }
    } else {
      const parent = stack[stack.length - 1];
      if (!parent?.node) {
        pushSkip();
      } else {
        const node: AppShortcutIconShape = {
          attrs: readAttributes(attributeText),
          children: [],
          tag: tag as AppShortcutIconShape["tag"],
        };
        parent.node.children.push(node);
        if (!selfClosing) stack.push({ node, tag });
      }
    }

    match = TAG_PATTERN.exec(cleaned);
  }

  if (!root) return null;

  const shapes = root.children;
  const paths: AppShortcutIconPath[] = [];
  collectLegacyPaths(shapes, paths);

  const viewBox = root.attrs.viewBox?.trim() || undefined;
  return { paths, rootAttrs: readRootAttrs(root.attrs), shapes, viewBox };
}

/** 根节点只保留呈现属性；宽高与 `viewBox` 由外层容器与渲染器接管。 */
function readRootAttrs(attrs: Record<string, string>): Record<string, string> {
  const rootAttrs: Record<string, string> = {};
  for (const name of ROOT_PRESENTATION_ATTRIBUTES) {
    const value = attrs[name];
    if (value !== undefined) rootAttrs[name] = value;
  }
  return rootAttrs;
}

function collectLegacyPaths(
  shapes: readonly AppShortcutIconShape[],
  target: AppShortcutIconPath[],
): void {
  for (const shape of shapes) {
    if (shape.tag === "path") {
      const d = shape.attrs.d?.trim();
      if (d) {
        const path: AppShortcutIconPath = { d };
        const clipRule = shape.attrs["clip-rule"];
        const fillRule = shape.attrs["fill-rule"];
        if (clipRule === "evenodd" || clipRule === "nonzero") {
          path.clipRule = clipRule;
        }
        if (fillRule === "evenodd" || fillRule === "nonzero") {
          path.fillRule = fillRule;
        }
        target.push(path);
      }
    }
    collectLegacyPaths(shape.children, target);
  }
}

function readAttributes(attributeText: string): Record<string, string> {
  const attrs: Record<string, string> = {};
  ATTRIBUTE_PATTERN.lastIndex = 0;
  let match: RegExpExecArray | null = ATTRIBUTE_PATTERN.exec(attributeText);
  while (match !== null) {
    const name = match[1];
    const value = match[2] ?? match[3] ?? match[4] ?? "";
    if (
      !DROPPED_ATTRIBUTE_PATTERN.test(name) &&
      !DROPPED_ATTRIBUTE_NAMES.has(name)
    ) {
      attrs[name] = value;
    }
    match = ATTRIBUTE_PATTERN.exec(attributeText);
  }
  return attrs;
}
