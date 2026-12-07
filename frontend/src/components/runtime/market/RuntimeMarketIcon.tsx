import clsx from "clsx";
import { useState } from "react";
import { driverMonogram } from "../runtimeModel";

/**
 * Host allowed to serve marketplace brand icons. The backend already drops any
 * other host, but the guard is repeated here so a malformed payload can never
 * turn into an arbitrary remote image request.
 */
const TRUSTED_ICON_PREFIX = "https://cdn.agentclientprotocol.com/";

/** Whether `url` is an official-CDN icon that is safe to render. */
export function isTrustedMarketIcon(
  url: string | null | undefined,
): url is string {
  return typeof url === "string" && url.startsWith(TRUSTED_ICON_PREFIX);
}

/**
 * 「ACP 市场」品牌图标位。
 *
 * 受信 CDN 图标加载成功则显示图标；域名不受信、加载失败或条目无图标时，
 * 平滑回退到首字母徽标，绝不出现破图占位。
 */
export function RuntimeMarketIcon({
  id,
  iconUrl,
  installed,
  variant,
}: {
  id: string;
  iconUrl: string | null;
  installed: boolean;
  variant: "row" | "detail";
}) {
  const [failed, setFailed] = useState(false);
  const showIcon = isTrustedMarketIcon(iconUrl) && !failed;

  return (
    <span
      aria-hidden
      className={clsx(
        "grid shrink-0 place-items-center overflow-hidden border font-semibold",
        variant === "row"
          ? "size-9 rounded-xl text-label-caps"
          : "size-11 rounded-2xl text-body-sm",
        installed || variant === "detail"
          ? "border-primary/40 bg-primary/10 text-primary"
          : "border-theme-control-border bg-theme-control text-on-surface-variant",
      )}
    >
      {showIcon ? (
        <img
          alt=""
          className="size-full object-contain p-1.5"
          loading="lazy"
          onError={() => setFailed(true)}
          referrerPolicy="no-referrer"
          src={iconUrl}
        />
      ) : (
        driverMonogram(id)
      )}
    </span>
  );
}
