/**
 * 一级「账号」工作区的配额展示派生（工单 419）。
 *
 * 纯函数、零 I/O：把控制面给的标准化 `AccountUsageSource` 折算成列表行紧凑指示、
 * 详情面板窗口卡片与引擎分组池化汇总。数值真相永远在后端快照里，这里只做呈现计算，
 * 绝不本地伪造或乐观推算余量。
 */
import type {
  AccountQuotaMode,
  AccountUsageSource,
  AccountUsageWindow,
} from "../../../types/agentProviders";

/** 余量语义档位；对应主题语义令牌，不使用任何硬编码色值。 */
export type QuotaTone = "healthy" | "warning" | "critical" | "neutral";

/** 低余量阈值：低于 10% 视为告急，低于 30% 视为吃紧。 */
const CRITICAL_REMAINING = 10;
const WARNING_REMAINING = 30;

export function lowRemainingTone(remainingPercent: number): QuotaTone {
  if (remainingPercent <= CRITICAL_REMAINING) return "critical";
  if (remainingPercent <= WARNING_REMAINING) return "warning";
  return "healthy";
}

export interface CompactQuotaIndicator {
  kind: "window" | "balance" | "none";
  /** 进度条百分比；`none` 时为 `null`，绝不渲染成 0。 */
  percent: number | null;
  label: string;
  tone: QuotaTone;
}

function tightestWindow(windows: AccountUsageWindow[]): AccountUsageWindow | null {
  if (windows.length === 0) return null;
  return windows.reduce((tightest, window) =>
    window.remaining_percent < tightest.remaining_percent ? window : tightest,
  );
}

/**
 * 列表行的紧凑配额指示：取最吃紧的窗口；没有窗口时退化为余额胶囊；
 * 两者都没有就是如实的「按量计费」，而不是一个 0% 的红色进度条。
 */
export function compactQuotaIndicator(
  source: AccountUsageSource | null,
): CompactQuotaIndicator {
  if (!source) {
    return { kind: "none", percent: null, label: "暂无配额快照", tone: "neutral" };
  }
  const window = tightestWindow(source.windows);
  if (window) {
    return {
      kind: "window",
      percent: Math.round(window.remaining_percent),
      label: window.label,
      tone: lowRemainingTone(window.remaining_percent),
    };
  }
  const balance = source.balances[0];
  if (balance) {
    const percent =
      balance.total && balance.total > 0
        ? Math.round((balance.remaining / balance.total) * 100)
        : null;
    return {
      kind: "balance",
      percent,
      label: `${balance.currency} ${balance.remaining}`,
      tone: percent === null ? "neutral" : lowRemainingTone(percent),
    };
  }
  return {
    kind: "none",
    percent: null,
    label: quotaModeLabel(source.quota_mode),
    tone: "neutral",
  };
}

/** 精确重置倒计时；没有重置时刻就如实返回 `null`。 */
export function formatResetCountdown(
  resetsAt: string | null | undefined,
  now: Date,
): string | null {
  if (!resetsAt) return null;
  const target = new Date(resetsAt).getTime();
  if (Number.isNaN(target)) return null;
  const deltaMinutes = Math.round((target - now.getTime()) / 60_000);
  if (deltaMinutes <= 0) return "已重置";
  const days = Math.floor(deltaMinutes / 1_440);
  const hours = Math.floor((deltaMinutes % 1_440) / 60);
  const minutes = deltaMinutes % 60;
  if (days > 0) return `${days} 天 ${hours} 小时`;
  if (hours > 0) return `${hours} 小时 ${minutes} 分`;
  return `${minutes} 分钟`;
}

export function quotaModeLabel(mode: AccountQuotaMode): string {
  switch (mode) {
    case "subscription_windows":
      return "订阅窗口配额";
    case "prepaid_balance":
      return "预付余额";
    case "pay_as_you_go_no_quota":
      return "按量计费（无固定窗口配额）";
    case "unsupported":
      return "该引擎不提供配额查询";
  }
}

export function windowDurationLabel(
  durationMins: number | null | undefined,
): string {
  if (durationMins === 300) return "5 小时窗口";
  if (durationMins === 10_080) return "7 天窗口";
  if (!durationMins) return "配额窗口";
  if (durationMins % 1_440 === 0) return `${durationMins / 1_440} 天窗口`;
  return `${Math.round(durationMins / 60)} 小时窗口`;
}

export interface EnginePoolSummary {
  accountCount: number;
  windowCount: number;
  /** 同引擎全部窗口的余量均值；没有窗口时为 `null`。 */
  remainingPercent: number | null;
  tone: QuotaTone;
}

/** 同引擎多账号池化余量：只汇总同一引擎，绝不跨引擎相加。 */
export function enginePoolSummary(
  sources: AccountUsageSource[],
  brand: string,
): EnginePoolSummary {
  const scoped = sources.filter((source) => source.driver === brand);
  const windows = scoped.flatMap((source) => source.windows);
  if (windows.length === 0) {
    return {
      accountCount: scoped.length,
      windowCount: 0,
      remainingPercent: null,
      tone: "neutral",
    };
  }
  const remaining =
    windows.reduce((total, window) => total + window.remaining_percent, 0) /
    windows.length;
  return {
    accountCount: scoped.length,
    windowCount: windows.length,
    remainingPercent: Math.round(remaining),
    tone: lowRemainingTone(remaining),
  };
}

/** 上次更新时间的展示文案。 */
export function formatCheckedAt(
  checkedAt: string | null | undefined,
  now: Date,
): string {
  if (!checkedAt) return "尚未拉取";
  const target = new Date(checkedAt).getTime();
  if (Number.isNaN(target)) return "尚未拉取";
  const deltaMinutes = Math.round((now.getTime() - target) / 60_000);
  if (deltaMinutes < 1) return "刚刚更新";
  if (deltaMinutes < 60) return `${deltaMinutes} 分钟前更新`;
  if (deltaMinutes < 1_440) return `${Math.floor(deltaMinutes / 60)} 小时前更新`;
  return `${Math.floor(deltaMinutes / 1_440)} 天前更新`;
}
