import { Cpu, Info, Sparkles } from "lucide-react";

import { AppBrandBadge } from "../apps/AppBrandBadge";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import type { AccountUsageSource } from "../../types/agentProviders";
import { storageLayoutLabel, type AccountRow } from "./accountsModel";

/** 网格卡片与紧凑列表行共用的原子契约。 */
export interface AccountItemProps {
  busy: boolean;
  onOpenInfo: () => void;
  onOpenModels: () => void;
  onOpenRuntime: () => void;
  onProbe: () => void;
  onRefreshQuota: () => void;
  onSetDefault: () => void;
  onToggleEnabled: () => void;
  probing: boolean;
  quotaRefreshing: boolean;
  row: AccountRow;
  usage: AccountUsageSource | null;
}

/** 账号项的固定头部：品牌徽章 + 显示名 + 身份徽章簇。 */
export function AccountIdentityHeader({
  row,
  size = "md",
}: {
  row: AccountRow;
  size?: "sm" | "md";
}) {
  return (
    <div className="flex min-w-0 items-center gap-2.5">
      <AppBrandBadge
        appKind={row.brand}
        className={size === "sm" ? "size-8 rounded-xl" : "size-9 rounded-xl"}
        displayName={row.displayName}
        iconClassName={size === "sm" ? "size-4" : "size-5"}
      />
      <div className="flex min-w-0 flex-col gap-1">
        <TruncatedText className="text-body-sm font-semibold text-on-surface">
          {row.displayName}
        </TruncatedText>
        <span className="flex min-w-0 flex-wrap items-center gap-1">
          <AccountIdentityBadges row={row} />
        </span>
      </div>
    </div>
  );
}

/** 「默认账号」/「本机槽位」/ 自由文本 `planLabel` / 停用 徽章簇。 */
export function AccountIdentityBadges({ row }: { row: AccountRow }) {
  return (
    <>
      {row.isDefaultForDriver ? <Badge tone="create">默认账号</Badge> : null}
      {row.planLabel ? <Badge tone="neutral">{row.planLabel}</Badge> : null}
      {row.isNativeSlot ? (
        <Badge tone="primary">本机槽位</Badge>
      ) : (
        <Badge tone="neutral">{storageLayoutLabel(row.storageLayout)}</Badge>
      )}
      {!row.enabled ? <Badge tone="neutral">已停用</Badge> : null}
    </>
  );
}

/**
 * 可点击的当前默认模型胶囊：点击进入「模型管理与验证」弹窗。
 *
 * 没有默认模型时如实显示「跟随运行时默认」，绝不伪造一个模型名。
 */
export function AccountDefaultModelPill({
  onOpen,
  row,
}: {
  onOpen: () => void;
  row: AccountRow;
}) {
  const slug = row.defaultModel?.trim() ?? "";
  const model = slug
    ? (row.models.find((entry) => entry.slug === slug)?.name ?? slug)
    : null;
  return (
    <Button
      aria-label={`当前默认模型 ${row.displayName}`}
      className="h-8 max-w-full rounded-full border border-theme-control-border/70 bg-theme-control/60 px-2.5 text-label-caps font-normal"
      onClick={onOpen}
      size="sm"
      type="button"
      variant="ghost"
    >
      <Sparkles aria-hidden className="mr-1.5 size-3.5 shrink-0 text-primary" />
      <TruncatedText className="min-w-0">
        {model ? `默认模型 ${model}` : "跟随运行时默认模型"}
      </TruncatedText>
    </Button>
  );
}

/** 三类单一职责弹窗的统一入口。 */
export function AccountDialogEntries({
  onOpenInfo,
  onOpenModels,
  onOpenRuntime,
  row,
}: {
  onOpenInfo: () => void;
  onOpenModels: () => void;
  onOpenRuntime: () => void;
  row: AccountRow;
}) {
  return (
    <div className="flex flex-wrap items-center gap-1">
      <Button
        aria-label={`模型管理与验证 ${row.displayName}`}
        onClick={onOpenModels}
        size="sm"
        type="button"
        variant="ghost"
      >
        <Sparkles aria-hidden className="mr-1 size-3.5" />
        模型
      </Button>
      <Button
        aria-label={`运行参数与环境变量 ${row.displayName}`}
        onClick={onOpenRuntime}
        size="sm"
        type="button"
        variant="ghost"
      >
        <Cpu aria-hidden className="mr-1 size-3.5" />
        运行参数
      </Button>
      <Button
        aria-label={`账号信息与绑定 ${row.displayName}`}
        onClick={onOpenInfo}
        size="sm"
        type="button"
        variant="ghost"
      >
        <Info aria-hidden className="mr-1 size-3.5" />
        信息与绑定
      </Button>
    </div>
  );
}
