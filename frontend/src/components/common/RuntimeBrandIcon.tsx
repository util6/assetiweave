import clsx from "clsx";

/**
 * 已装运行时的矢量品牌标识（Issue 385）。
 *
 * 只用内联 SVG 与 `currentColor`：没有外部图片请求，也天然适配 ADR-0009 的深浅色主题
 * （浅色走 `text-primary`，暗色由主题 token 决定），因此**不出现任何原始 Hex 色值**。
 * 组件放在 `components/common`，后续重写详情面板的工单（issue 387）可以直接复用。
 */
export type RuntimeBrandDriver =
  | "claude"
  | "codex"
  | "antigravity"
  | "opencode";

const BRAND_DRIVERS: readonly string[] = [
  "claude",
  "codex",
  "antigravity",
  "opencode",
];

/** 是否为有专属品牌标识的运行时。 */
export function isBrandRuntimeDriver(driver: string): boolean {
  return BRAND_DRIVERS.includes(driver);
}

export function RuntimeBrandIcon({
  className,
  driver,
  size = 20,
}: {
  className?: string;
  driver: string;
  size?: number;
}) {
  const shared = {
    "aria-hidden": true,
    className: clsx("shrink-0", className),
    fill: "none",
    height: size,
    stroke: "currentColor",
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    strokeWidth: 1.6,
    viewBox: "0 0 24 24",
    width: size,
  };

  switch (driver as RuntimeBrandDriver) {
    case "claude":
      // 星芒：以八向辐射表达 Anthropic 的放射标记。
      return (
        <svg {...shared}>
          <path d="M12 3.2v17.6M3.2 12h17.6" />
          <path d="M5.9 5.9l12.2 12.2M18.1 5.9L5.9 18.1" opacity="0.65" />
          <circle cx="12" cy="12" r="2.4" fill="currentColor" stroke="none" />
        </svg>
      );
    case "codex":
      // 六边形结：取意 Codex 的编织绳结轮廓。
      return (
        <svg {...shared}>
          <path d="M12 3.4l7.4 4.3v8.6L12 20.6l-7.4-4.3V7.7z" />
          <path d="M8.4 12h7.2" />
          <path d="M12 8.1v7.8" opacity="0.55" />
        </svg>
      );
    case "antigravity":
      // 轨道与掠过的小行星：Antigravity 的引力轨道隐喻。
      return (
        <svg {...shared}>
          <ellipse cx="12" cy="12" rx="9" ry="4.4" transform="rotate(-24 12 12)" />
          <circle cx="12" cy="12" r="3" />
          <circle cx="19.1" cy="7.2" r="1.5" fill="currentColor" stroke="none" />
        </svg>
      );
    case "opencode":
      // 终端提示符：opencode 以 `opencode acp` 提供 ACP 端点。
      return (
        <svg {...shared}>
          <rect height="15" rx="4" width="18" x="3" y="4.5" />
          <path d="M7.6 10l2.4 2.2-2.4 2.2" />
          <path d="M12.8 14.4h3.6" opacity="0.7" />
        </svg>
      );
    default:
      return null;
  }
}
