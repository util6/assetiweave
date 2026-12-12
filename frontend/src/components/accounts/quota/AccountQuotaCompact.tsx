import clsx from "clsx";

import type { AccountUsageSource } from "../../../types/agentProviders";
import { compactQuotaIndicator, type QuotaTone } from "./usageModel";

/** 语义令牌映射：全部走主题令牌，绝不使用硬编码色值。 */
export const QUOTA_TONE_CLASSES: Record<QuotaTone, string> = {
  healthy: "bg-status-create",
  warning: "bg-status-update",
  critical: "bg-status-remove",
  neutral: "bg-theme-control-border",
};

export const QUOTA_TONE_TEXT_CLASSES: Record<QuotaTone, string> = {
  healthy: "text-status-create",
  warning: "text-status-update",
  critical: "text-status-remove",
  neutral: "text-on-surface-variant",
};

/**
 * 列表行内的紧凑配额指示。
 *
 * 有窗口时渲染余量进度条；只有余额时渲染余额胶囊；两者皆无时如实显示
 * 「按量计费（无固定窗口配额）」，绝不渲染一个会被误读成真实额度的数字。
 */
export function AccountQuotaCompact({
  source,
}: {
  source: AccountUsageSource | null;
}) {
  const indicator = compactQuotaIndicator(source);

  if (indicator.kind === "none") {
    return (
      <span
        className="shrink-0 text-label-caps text-on-surface-variant"
        data-account-quota="none"
      >
        {indicator.label}
      </span>
    );
  }

  return (
    <span
      className="flex shrink-0 items-center gap-1.5"
      data-account-quota={indicator.kind}
      aria-label={indicator.label}
    >
      <span
        aria-hidden="true"
        className="h-1.5 w-10 shrink-0 overflow-hidden rounded-full bg-theme-control-border/60"
      >
        <span
          className={clsx(
            "block h-full rounded-full transition-[width] duration-300",
            QUOTA_TONE_CLASSES[indicator.tone],
          )}
          style={{ width: `${Math.max(0, Math.min(100, indicator.percent ?? 0))}%` }}
        />
      </span>
      <span
        className={clsx(
          "text-label-caps tabular-nums",
          QUOTA_TONE_TEXT_CLASSES[indicator.tone],
        )}
      >
        {indicator.percent === null ? indicator.label : `${indicator.percent}%`}
      </span>
    </span>
  );
}
