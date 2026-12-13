import clsx from "clsx";
import { ChevronRight } from "lucide-react";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { isHexColor } from "../../theme/colorValidation";
import type { AccountUsageSource } from "../../types/agentProviders";
import {
  authMethodLabel,
  storageLayoutLabel,
  type AccountRow,
} from "./accountsModel";
import { AccountQuotaCompact } from "./quota/AccountQuotaCompact";

/**
 * 左栏单条账号。密度对齐「对话记录」列表：主标题 + 副信息两行式。
 *
 * 配额插槽由工单 419 接入：渲染窗口余量进度条或余额胶囊；没有配额数据时
 * 如实显示「按量计费（无固定窗口配额）」，绝不渲染占位假数字。
 */
export function AccountListRow({
  active,
  onSelect,
  row,
  usage,
}: {
  active: boolean;
  onSelect: () => void;
  row: AccountRow;
  usage: AccountUsageSource | null;
}) {
  const accent = row.accentColor && isHexColor(row.accentColor)
    ? row.accentColor
    : null;

  return (
    <Button
      aria-current={active ? "true" : undefined}
      className={clsx(
        "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border px-3 py-2.5 text-left font-normal transition-all",
        active
          ? "border-theme-nav-active-border bg-theme-nav-active text-theme-nav-active-fg shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] hover:bg-theme-nav-active"
          : "border-transparent text-on-surface hover:border-theme-control-border hover:bg-theme-nav-hover",
      )}
      onClick={onSelect}
      type="button"
      variant="ghost"
    >
      <span
        aria-hidden="true"
        className={clsx(
          "size-2.5 shrink-0 rounded-full",
          accent ? undefined : "bg-theme-control-border",
        )}
        data-account-accent=""
        style={accent ? { backgroundColor: accent } : undefined}
      />

      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <TruncatedText className="text-body-sm font-semibold">
            {row.displayName}
          </TruncatedText>
          {row.isDefaultForDriver ? (
            <Badge tone="create">默认</Badge>
          ) : null}
          {row.planLabel ? (
            <Badge tone="neutral">{row.planLabel}</Badge>
          ) : null}
          {row.isNativeSlot ? (
            <Badge tone="primary">本机默认</Badge>
          ) : (
            <Badge tone="neutral">{storageLayoutLabel(row.storageLayout)}</Badge>
          )}
          {!row.enabled ? <Badge tone="neutral">已停用</Badge> : null}
        </span>
        <span className="mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
          <TruncatedText className="max-w-40">
            {row.accountIdentifier ?? "未登记账号标识"}
          </TruncatedText>
          <Badge tone="neutral">{authMethodLabel(row.authMethod)}</Badge>
          <AccountQuotaCompact source={usage} />
        </span>
      </span>

      <ChevronRight
        aria-hidden
        className="size-4 shrink-0 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
      />
    </Button>
  );
}
