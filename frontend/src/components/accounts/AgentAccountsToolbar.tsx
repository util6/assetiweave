import { LayoutGrid, List, RefreshCw, ServerCog, Sparkles } from "lucide-react";

import {
  DataToolbar,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarSearch,
  ToolbarViewToggle,
  type ToolbarViewOption,
} from "../common/DataToolbar";
import { PillTabs, type PillTabItem } from "../common/PillTabs";
import type {
  AccountBrandFilter,
  AccountStatusFilter,
  AccountViewMode,
} from "./accountsModel";

const VIEW_OPTIONS: ToolbarViewOption<AccountViewMode>[] = [
  {
    icon: <LayoutGrid aria-hidden className="size-4" />,
    label: "卡片网格",
    value: "grid",
  },
  {
    icon: <List aria-hidden className="size-4" />,
    label: "紧凑列表",
    value: "list",
  },
];

export interface AgentAccountsToolbarProps {
  batchProbeLabel?: string;
  batchProbing?: boolean;
  brandItems: PillTabItem<AccountBrandFilter>[];
  brandFilter: AccountBrandFilter;
  onBatchProbe?: () => void;
  onBrandChange: (brand: AccountBrandFilter) => void;
  onOpenEngineLedger?: () => void;
  onQueryChange: (query: string) => void;
  onRefresh: () => void;
  onStatusChange: (status: AccountStatusFilter) => void;
  onViewModeChange: (mode: AccountViewMode) => void;
  query: string;
  status: AccountStatusFilter;
  statusItems: PillTabItem<AccountStatusFilter>[];
  viewMode: AccountViewMode;
}

/**
 * 账号画布的唯一工具栏：品牌筛选胶囊 / 关键词搜索 / 状态筛选 / 网格⇄列表切换。
 *
 * 页面内不再自绘筛选行 —— 工作台严守「页头 + 唯一工具栏 + 主内容区」。
 */
export function AgentAccountsToolbar({
  batchProbeLabel = "批量探活",
  batchProbing = false,
  brandFilter,
  brandItems,
  onBatchProbe,
  onBrandChange,
  onOpenEngineLedger,
  onQueryChange,
  onRefresh,
  onStatusChange,
  onViewModeChange,
  query,
  status,
  statusItems,
  viewMode,
}: AgentAccountsToolbarProps) {
  return (
    <DataToolbar
      actions={
        <>
          {onBatchProbe ? (
            <ToolbarActionButton
              disabled={batchProbing}
              icon={
                <Sparkles
                  aria-hidden
                  className={`size-4 ${batchProbing ? "animate-pulse" : ""}`}
                />
              }
              label={batchProbeLabel}
              onClick={onBatchProbe}
              text={batchProbeLabel}
            />
          ) : null}
          {onOpenEngineLedger ? (
            <ToolbarActionButton
              icon={<ServerCog aria-hidden className="size-4" />}
              label="引擎台账"
              onClick={onOpenEngineLedger}
              text="引擎台账"
            />
          ) : null}
          <ToolbarActionButton
            icon={<RefreshCw aria-hidden className="size-4" />}
            label="刷新"
            onClick={onRefresh}
            text="刷新"
          />
          <ToolbarViewToggle
            ariaLabel="账号视图切换"
            onChange={onViewModeChange}
            options={VIEW_OPTIONS}
            value={viewMode}
          />
        </>
      }
      ariaLabel="Agent 账号与凭证工具栏"
      leading={
        <>
          <ToolbarSearch
            ariaLabel="搜索账号"
            onChange={(value) => onQueryChange(value)}
            placeholder="搜索显示名 / 邮箱 / 订阅标签"
            value={query}
          />
          <ToolbarCluster ariaLabel="品牌筛选">
            <PillTabs<AccountBrandFilter>
              activeId={brandFilter}
              ariaLabel="Agent 账号品牌筛选"
              items={brandItems}
              onSelect={(id) => onBrandChange(id)}
              size="sm"
            />
          </ToolbarCluster>
          <ToolbarCluster ariaLabel="状态筛选">
            <PillTabs<AccountStatusFilter>
              activeId={status}
              ariaLabel="账号状态筛选"
              items={statusItems}
              onSelect={(id) => onStatusChange(id)}
              size="sm"
            />
          </ToolbarCluster>
        </>
      }
    />
  );
}
