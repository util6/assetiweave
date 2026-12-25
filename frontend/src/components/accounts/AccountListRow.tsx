import { Mail } from "lucide-react";

import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { authMethodLabel } from "./accountsModel";
import { AccountAtomicActions } from "./AccountAtomicActions";
import {
  AccountConnectivityNote,
  AccountDefaultModelPill,
  AccountDialogEntries,
  AccountIdentityHeader,
  type AccountItemProps,
} from "./AccountAtomicParts";
import { AccountQuotaCompact } from "./quota/AccountQuotaCompact";

/**
 * 紧凑列表行：与网格卡片同一套原子信息，只是排成一行以便上百账号快速盘点。
 *
 * 品牌图标统一用默认 `tone="brand"`（图标中心已上色按用户配色，未上色按中性灰），
 * 不再用 `accentColor` 画一个容易被误读成状态灯的小圆点。
 */
export function AccountListRow({
  busy,
  onOpenInfo,
  onOpenModels,
  onOpenRuntime,
  onProbe,
  onRefreshQuota,
  onSetDefault,
  onToggleEnabled,
  probing,
  quotaRefreshing,
  row,
  usage,
}: AccountItemProps) {
  return (
    <div
      className="flex min-w-0 flex-wrap items-center gap-3 rounded-xl border border-theme-card-border/60 bg-theme-card/40 px-3 py-2 transition-colors hover:border-theme-control-border hover:bg-theme-nav-hover"
      data-account-row={row.instanceId}
    >
      <div className="min-w-0 flex-1">
        <AccountIdentityHeader row={row} size="sm" />
        <AccountConnectivityNote compact row={row} />
      </div>

      <div className="flex min-w-0 items-center gap-1.5 text-label-caps text-on-surface-variant">
        <Mail aria-hidden className="size-3.5 shrink-0" />
        <TruncatedText className="max-w-40">
          {row.accountIdentifier ?? "未登记账号标识"}
        </TruncatedText>
        <Badge emphasis="subtle" tone="neutral">
          {authMethodLabel(row.authMethod)}
        </Badge>
      </div>

      <AccountDefaultModelPill onOpen={onOpenModels} row={row} />
      <AccountQuotaCompact source={usage} />

      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <AccountAtomicActions
          busy={busy}
          onProbe={onProbe}
          onRefreshQuota={onRefreshQuota}
          onSetDefault={onSetDefault}
          onToggleEnabled={onToggleEnabled}
          probing={probing}
          quotaRefreshing={quotaRefreshing}
          row={row}
        />
        <AccountDialogEntries
          onOpenInfo={onOpenInfo}
          onOpenModels={onOpenModels}
          onOpenRuntime={onOpenRuntime}
          row={row}
        />
      </div>
    </div>
  );
}
