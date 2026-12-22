import { ChevronDown, ChevronRight, Loader2, RefreshCw } from "lucide-react";
import type { ReactNode } from "react";

import { AppBrandBadge } from "../apps/AppBrandBadge";
import { Button } from "../ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";
import type { AccountUsageSource } from "../../types/agentProviders";
import type { AccountBrandGroup } from "./accountsModel";
import { summarizeGroupConnectivity } from "./accountConnectivity";
import { AccountEngineQuotaSummary } from "./quota/AccountEngineQuotaSummary";

/**
 * 可折叠的品牌分组：组头带品牌徽章、启用计数与同引擎池化配额摘要。
 *
 * 池化摘要只汇总该引擎自己的账号，绝不跨引擎相加；没有任何窗口数据时如实留空。
 */
export function AccountBrandGroupSection({
  children,
  collapsed,
  group,
  onProbeGroup,
  onToggle,
  probingGroup = false,
  usageSources,
}: {
  children: ReactNode;
  collapsed: boolean;
  group: AccountBrandGroup;
  onProbeGroup?: () => void;
  onToggle: () => void;
  probingGroup?: boolean;
  usageSources: AccountUsageSource[];
}) {
  const summary = summarizeGroupConnectivity(group.rows);
  return (
    <section
      className="flex min-w-0 flex-col gap-2"
      data-account-group={group.brand}
    >
      <header className="flex min-w-0 flex-wrap items-center justify-between gap-2 px-1">
        <Button
          aria-expanded={!collapsed}
          className="h-9 px-2 font-normal"
          onClick={onToggle}
          size="sm"
          type="button"
          variant="ghost"
        >
          {collapsed ? (
            <ChevronRight aria-hidden className="mr-1.5 size-4" />
          ) : (
            <ChevronDown aria-hidden className="mr-1.5 size-4" />
          )}
          <AppBrandBadge
            appKind={group.brand}
            className="mr-2 size-7 rounded-xl"
            displayName={group.label}
            iconClassName="size-4"
          />
          <span className="text-label-caps uppercase text-on-surface-variant">
            {group.label}
          </span>
        </Button>
        <span className="flex flex-wrap items-center gap-3">
          {onProbeGroup ? (
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  disabled={probingGroup}
                  onClick={onProbeGroup}
                  size="sm"
                  type="button"
                  variant="ghost"
                >
                  {probingGroup ? (
                    <Loader2
                      aria-hidden
                      className="mr-1 size-3.5 animate-spin"
                    />
                  ) : (
                    <RefreshCw aria-hidden className="mr-1 size-3.5" />
                  )}
                  探活本组
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                并发探活「{group.label}」下所有已启用账号
              </TooltipContent>
            </Tooltip>
          ) : null}
          <AccountEngineQuotaSummary
            brand={group.brand}
            sources={usageSources}
          />
          <span className="flex items-center gap-1.5 text-label-caps text-on-surface-variant">
            <span
              className={
                summary.connectedCount > 0 ? "text-status-create" : undefined
              }
            >
              已连通 {summary.connectedCount}
            </span>
            <span aria-hidden>·</span>
            <span
              className={
                summary.issueCount > 0 ? "text-status-remove" : undefined
              }
            >
              异常 {summary.issueCount}
            </span>
            <span aria-hidden>·</span>
            <span>
              启用 {group.enabledCount} / {group.rows.length}
            </span>
          </span>
        </span>
      </header>
      {collapsed ? null : children}
    </section>
  );
}
