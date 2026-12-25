import { AlertCircle, ChevronRight, Cpu, Info, Sparkles } from "lucide-react";

import { AppBrandBadge } from "../apps/AppBrandBadge";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import type { AccountUsageSource } from "../../types/agentProviders";
import { formatCheckedAt } from "../runtime/runtimeModel";
import { resolveAccountConnectivity } from "./accountConnectivity";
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
      <div className="flex min-w-0 flex-col gap-0.5">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <TruncatedText
            className={
              size === "sm"
                ? "text-[13px] font-semibold leading-[18px] text-on-surface"
                : "text-[13.5px] font-semibold leading-[18px] text-on-surface"
            }
          >
            {row.displayName}
          </TruncatedText>
          <span className="inline-flex min-w-0 flex-wrap items-center gap-1">
            <AccountIdentityBadges row={row} />
          </span>
        </div>
        <div className="flex min-w-0 flex-wrap items-center gap-1 text-caption text-outline">
          {row.planLabel ? (
            <>
              <span>{row.planLabel}</span>
              <span aria-hidden>·</span>
            </>
          ) : null}
          <span>
            {row.isNativeSlot
              ? "本机槽位"
              : storageLayoutLabel(row.storageLayout)}
          </span>
        </div>
      </div>
    </div>
  );
}

/** 连通态主徽章：五态语义只从后端快照字段派生。 */
export function AccountConnectivityBadge({ row }: { row: AccountRow }) {
  const connectivity = resolveAccountConnectivity(row);
  return <Badge tone={connectivity.tone}>{connectivity.label}</Badge>;
}

/** 账号卡片 / 列表行内联的一行连通诊断或实时模型数量事实。 */
export function AccountConnectivityNote({
  compact = false,
  row,
}: {
  compact?: boolean;
  row: AccountRow;
}) {
  const connectivity = resolveAccountConnectivity(row);
  if (connectivity.status === "disabled") {
    return null;
  }
  if (
    connectivity.status === "auth_required" ||
    connectivity.status === "error"
  ) {
    const text =
      connectivity.detail ??
      (connectivity.status === "auth_required"
        ? "凭证失效，请重新登录或更新凭证"
        : "连接失败，请点击探活重试");
    return (
      <div
        className={`flex min-w-0 items-center gap-1.5 text-label-caps text-status-remove ${compact ? "mt-0.5" : ""}`}
      >
        <AlertCircle aria-hidden className="size-3.5 shrink-0" />
        <TruncatedText className="min-w-0">{text}</TruncatedText>
      </div>
    );
  }
  if (connectivity.status === "unverified") {
    const text =
      connectivity.detail ??
      "尚未完成实测探活 · 点击刷新按钮确认连通并获取模型";
    return (
      <div
        className={`flex min-w-0 items-center gap-1.5 text-label-caps ${connectivity.detail ? "text-status-update" : "text-on-surface-variant"} ${compact ? "mt-0.5" : ""}`}
      >
        <TruncatedText className="min-w-0">{text}</TruncatedText>
      </div>
    );
  }
  if (connectivity.isStaleModelsCache) {
    const text = `模型为历史缓存（共 ${connectivity.discoveredModelCount} 个）· 上次探活 ${formatCheckedAt(row.checkedAt)}`;
    return (
      <div
        className={`flex min-w-0 items-center gap-1.5 text-label-caps text-status-update ${compact ? "mt-0.5" : ""}`}
      >
        <TruncatedText className="min-w-0">{text}</TruncatedText>
      </div>
    );
  }
  const text = `ACP 已发现 ${connectivity.discoveredModelCount} 个模型 · 上次探活 ${formatCheckedAt(row.checkedAt)}`;
  return (
    <div
      className={`flex min-w-0 items-center gap-1.5 text-label-caps text-on-surface-variant ${compact ? "mt-0.5" : ""}`}
    >
      <TruncatedText className="min-w-0">{text}</TruncatedText>
    </div>
  );
}

/** 连通态 / 缓存模型 /「默认账号」核心状态徽章簇。 */
export function AccountIdentityBadges({ row }: { row: AccountRow }) {
  return (
    <>
      <AccountConnectivityBadge row={row} />
      {row.modelsRetained ? <Badge tone="update">缓存模型</Badge> : null}
      {row.isDefaultForDriver ? <Badge tone="create">默认账号</Badge> : null}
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
      className="h-7 max-w-full rounded-xl border border-theme-control-border/60 bg-theme-control/75 px-2.5 text-caption font-medium text-on-surface"
      onClick={onOpen}
      size="sm"
      type="button"
      variant="ghost"
    >
      <Sparkles aria-hidden className="mr-1.5 size-3.5 shrink-0 text-primary" />
      <TruncatedText className="min-w-0">
        {model ? `默认模型 ${model}` : "跟随运行时默认模型"}
      </TruncatedText>
      <ChevronRight
        aria-hidden
        className="ml-0.5 size-3.5 shrink-0 opacity-55"
      />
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
