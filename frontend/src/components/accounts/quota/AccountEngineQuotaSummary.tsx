import clsx from "clsx";

import type { AccountUsageSource } from "../../../types/agentProviders";
import { QUOTA_TONE_TEXT_CLASSES } from "./AccountQuotaCompact";
import { enginePoolSummary } from "./usageModel";

/**
 * 引擎分组头部的同引擎池化余量汇总。
 *
 * 只汇总该引擎自己的账号，绝不跨引擎相加；没有任何窗口数据时如实留空，
 * 不渲染一个会被当成真实额度的数字。
 */
export function AccountEngineQuotaSummary({
  brand,
  sources,
}: {
  brand: string;
  sources: AccountUsageSource[];
}) {
  const summary = enginePoolSummary(sources, brand);
  if (summary.remainingPercent === null) return null;

  return (
    <span
      className={clsx(
        "text-label-caps tabular-nums",
        QUOTA_TONE_TEXT_CLASSES[summary.tone],
      )}
      data-engine-pool={brand}
      aria-label={`同引擎 ${summary.accountCount} 个账号的池化余量`}
    >
      池化余量 {summary.remainingPercent}%
    </span>
  );
}
