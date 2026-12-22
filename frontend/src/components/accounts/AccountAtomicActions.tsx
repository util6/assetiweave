import { Loader2, Power, RefreshCw, Star, Timer } from "lucide-react";

import { Button } from "../ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";
import type { AccountRow } from "./accountsModel";

export interface AccountAtomicActionsProps {
  busy: boolean;
  onProbe: () => void;
  onRefreshQuota: () => void;
  onSetDefault: () => void;
  onToggleEnabled: () => void;
  probing: boolean;
  quotaRefreshing: boolean;
  row: AccountRow;
}

/**
 * 账号项上的原地快捷操作：单账号探活、刷新配额、一键设为引擎默认账号、启停。
 *
 * 全部走实例级命令，不打开任何弹窗；失败只走全局通知广播站。
 */
export function AccountAtomicActions({
  busy,
  onProbe,
  onRefreshQuota,
  onSetDefault,
  onToggleEnabled,
  probing,
  quotaRefreshing,
  row,
}: AccountAtomicActionsProps) {
  const locked = busy || probing;
  return (
    <div className="flex flex-wrap items-center gap-1">
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            aria-label={`单账号探活 ${row.displayName}`}
            disabled={locked}
            onClick={onProbe}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            {probing ? (
              <Loader2 aria-hidden className="size-3.5 animate-spin" />
            ) : (
              <RefreshCw aria-hidden className="size-3.5" />
            )}
          </Button>
        </TooltipTrigger>
        <TooltipContent>探活并实时刷新模型</TooltipContent>
      </Tooltip>
      <Button
        aria-label={`刷新配额 ${row.displayName}`}
        disabled={locked || quotaRefreshing}
        onClick={onRefreshQuota}
        size="icon-sm"
        type="button"
        variant="ghost"
      >
        {quotaRefreshing ? (
          <Loader2 aria-hidden className="size-3.5 animate-spin" />
        ) : (
          <Timer aria-hidden className="size-3.5" />
        )}
      </Button>
      {!row.isDefaultForDriver && row.enabled ? (
        <Button
          aria-label={`设为默认账号 ${row.displayName}`}
          disabled={locked}
          onClick={onSetDefault}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <Star aria-hidden className="size-3.5" />
        </Button>
      ) : null}
      <Button
        aria-label={`${row.enabled ? "停用账号" : "启用账号"} ${row.displayName}`}
        disabled={locked}
        onClick={onToggleEnabled}
        size="icon-sm"
        type="button"
        variant="ghost"
      >
        <Power aria-hidden className="size-3.5" />
      </Button>
    </div>
  );
}
