import clsx from "clsx";
import { ChevronRight } from "lucide-react";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { isHexColor } from "../../theme/colorValidation";
import {
  authMethodLabel,
  storageLayoutLabel,
  type AccountRow,
} from "./accountsModel";

/**
 * 左栏单条账号。密度对齐「对话记录」列表：主标题 + 副信息两行式。
 *
 * 配额插槽是**预留位**：工单 419 落地前这里只占位、绝不渲染任何数字，
 * 免得用户把占位当成真实额度。
 */
export function AccountListRow({
  active,
  onSelect,
  row,
}: {
  active: boolean;
  onSelect: () => void;
  row: AccountRow;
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
          {/* 预留的紧凑配额插槽：工单 419 接入前保持空位，不渲染任何数值。 */}
          <span
            aria-hidden="true"
            className="h-1.5 w-10 shrink-0 rounded-full bg-theme-control-border/60"
            data-account-quota-slot=""
          />
        </span>
      </span>

      <ChevronRight
        aria-hidden
        className="size-4 shrink-0 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
      />
    </Button>
  );
}
