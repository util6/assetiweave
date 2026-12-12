import { useMemo } from "react";
import clsx from "clsx";
import { Loader2, RefreshCw } from "lucide-react";

import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import type { AccountUsageSource } from "../../../types/agentProviders";
import {
  QUOTA_TONE_CLASSES,
  QUOTA_TONE_TEXT_CLASSES,
} from "./AccountQuotaCompact";
import {
  formatCheckedAt,
  formatResetCountdown,
  lowRemainingTone,
  quotaModeLabel,
  windowDurationLabel,
} from "./usageModel";

export interface AccountQuotaPanelProps {
  busy: boolean;
  now: Date;
  onRefresh: () => void;
  refreshing: boolean;
  source: AccountUsageSource | null;
}

/**
 * 右栏详情里的配额 / 余额卡片。
 *
 * `manual_only` 账号明确只提供手动刷新按钮，并在文案上说明后台绝不会自动拉取 ——
 * 这正是防上游风控的硬契约在界面上的兑现。
 */
export function AccountQuotaPanel({
  busy,
  now,
  onRefresh,
  refreshing,
  source,
}: AccountQuotaPanelProps) {
  const manualOnly = source?.refresh_policy === "manual_only";
  const countdowns = useMemo(
    () =>
      new Map(
        (source?.windows ?? []).map((window) => [
          window.id,
          formatResetCountdown(window.resets_at, now),
        ]),
      ),
    [source?.windows, now],
  );

  return (
    <Panel className="shrink-0" padding="md">
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h4 className="text-body-sm font-semibold text-on-surface">配额与余额</h4>
          <Badge tone="neutral">
            {source ? quotaModeLabel(source.quota_mode) : "暂无配额快照"}
          </Badge>
          {source?.plan_label ? (
            <Badge tone="primary">{source.plan_label}</Badge>
          ) : null}
          {manualOnly ? <Badge tone="update">仅手动刷新</Badge> : null}
        </div>
        <Button
          disabled={busy || refreshing}
          onClick={onRefresh}
          size="sm"
          variant={manualOnly ? "default" : "outline"}
        >
          {refreshing ? (
            <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
          ) : (
            <RefreshCw aria-hidden className="mr-1.5 size-4" />
          )}
          刷新配额
        </Button>
      </div>

      {manualOnly ? (
        <p className="mt-2 text-label-caps text-on-surface-variant">
          该引擎的配额查询会直接请求上游平台，因此被锁定为仅手动刷新：进入页面与后台批量刷新一律跳过它，只有点击上面的按钮才会拉取一次。
        </p>
      ) : null}

      {source && source.windows.length > 0 ? (
        <div className="mt-3 flex flex-col gap-2.5">
          {source.windows.map((window) => {
            const tone = lowRemainingTone(window.remaining_percent);
            const countdown = countdowns.get(window.id);
            return (
              <div className="flex flex-col gap-1" key={window.id}>
                <div className="flex min-w-0 items-baseline justify-between gap-2">
                  <TruncatedText className="min-w-0 text-body-sm text-on-surface">
                    {windowDurationLabel(window.window_duration_mins)}
                    <span className="ml-1.5 text-label-caps text-on-surface-variant">
                      {window.label}
                    </span>
                  </TruncatedText>
                  <span
                    className={clsx(
                      "shrink-0 text-label-caps tabular-nums",
                      QUOTA_TONE_TEXT_CLASSES[tone],
                    )}
                  >
                    剩余 {Math.round(window.remaining_percent)}%
                  </span>
                </div>
                <span
                  aria-hidden="true"
                  className="h-2 w-full overflow-hidden rounded-full bg-theme-control-border/60"
                >
                  <span
                    className={clsx(
                      "block h-full rounded-full transition-[width] duration-300",
                      QUOTA_TONE_CLASSES[tone],
                    )}
                    style={{
                      width: `${Math.max(0, Math.min(100, window.remaining_percent))}%`,
                    }}
                  />
                </span>
                <span className="text-label-caps text-on-surface-variant">
                  {countdown ? `${countdown}后重置` : "未提供重置时刻"}
                </span>
              </div>
            );
          })}
        </div>
      ) : null}

      {source && source.balances.length > 0 ? (
        <dl className="mt-3 grid gap-1.5 text-body-sm">
          {source.balances.map((balance) => (
            <div
              className="flex min-w-0 items-baseline gap-2"
              key={`${balance.currency}-${balance.remaining}`}
            >
              <dt className="w-24 shrink-0 text-on-surface-variant">余额</dt>
              <dd className="min-w-0 flex-1 tabular-nums text-on-surface">
                {balance.currency} {balance.remaining}
                {balance.total ? ` / ${balance.total}` : ""}
              </dd>
            </div>
          ))}
        </dl>
      ) : null}

      {source && source.windows.length === 0 && source.balances.length === 0 ? (
        <p className="mt-3 text-body-sm text-on-surface-variant">
          {quotaModeLabel(source.quota_mode)}
          {source.unavailable_message ? ` · ${source.unavailable_message}` : ""}
        </p>
      ) : null}

      <p className="mt-3 text-label-caps text-on-surface-variant">
        {formatCheckedAt(source?.checked_at, now)}
      </p>
    </Panel>
  );
}
