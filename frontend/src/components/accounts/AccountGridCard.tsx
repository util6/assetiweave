import { Mail } from "lucide-react";

import { Badge } from "../foundation/Badge";
import { Panel } from "../foundation/Panel";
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
 * 账号网格卡片：一张卡只回答「这是谁、默认跑什么模型、还剩多少配额、现在能干什么」。
 *
 * 品牌图标统一用默认 `tone="brand"`：图标中心已上色按用户配色，未上色按中性灰。
 */
export function AccountGridCard({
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
    <Panel
      className="flex min-w-0 flex-col gap-3"
      data-account-card={row.instanceId}
      padding="md"
    >
      <AccountIdentityHeader row={row} />

      <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
        <Mail aria-hidden className="size-3.5 shrink-0" />
        <TruncatedText className="max-w-48">
          {row.accountIdentifier ?? "未登记账号标识"}
        </TruncatedText>
        <Badge emphasis="subtle" tone="neutral">
          {authMethodLabel(row.authMethod)}
        </Badge>
      </div>

      <AccountConnectivityNote row={row} />

      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <AccountDefaultModelPill onOpen={onOpenModels} row={row} />
        <AccountQuotaCompact source={usage} />
      </div>

      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 border-t border-theme-card-border/50 pt-2">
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
    </Panel>
  );
}
