import {
  Download,
  Filter,
  Layers,
  LayoutGrid,
  List,
  Plus,
  RefreshCw,
  ServerCog,
  Sparkles,
} from "lucide-react";
import { useMemo } from "react";

import {
  ResponsiveDataToolbar,
  ToolbarSingleSelectDropdown,
  ToolbarViewToggle,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarSelectOption,
  type ToolbarViewOption,
} from "../common/DataToolbar";
import type { PillTabItem } from "../common/PillTabs";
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
  onAddAccount?: () => void;
  onBatchProbe?: () => void;
  onBrandChange: (brand: AccountBrandFilter) => void;
  onImport?: () => void;
  onOpenAcpEngines?: () => void;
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
 * 账号画布的唯一工具栏：搜索 / 视图切换 / 品牌与状态下拉筛选 /
 * 右侧固定顺序：[直接动作] → [弹窗按钮] → [···] → [添加账号主色按钮]。
 */
export function AgentAccountsToolbar({
  batchProbeLabel = "批量探活",
  batchProbing = false,
  brandFilter,
  brandItems,
  onAddAccount,
  onBatchProbe,
  onBrandChange,
  onImport,
  onOpenAcpEngines,
  onQueryChange,
  onRefresh,
  onStatusChange,
  onViewModeChange,
  query,
  status,
  statusItems,
  viewMode,
}: AgentAccountsToolbarProps) {
  const brandOptions = useMemo<ToolbarSelectOption<AccountBrandFilter>[]>(
    () =>
      brandItems.map((item) => ({
        value: item.id,
        label:
          item.id === "all"
            ? item.count !== undefined
              ? `全部品牌 (${item.count})`
              : "全部品牌"
            : item.count !== undefined
              ? `${item.label} (${item.count})`
              : item.label,
      })),
    [brandItems],
  );

  const statusOptions = useMemo<ToolbarSelectOption<AccountStatusFilter>[]>(
    () =>
      statusItems.map((item) => ({
        value: item.id,
        label: item.id === "all" ? "全部状态" : item.label,
      })),
    [statusItems],
  );

  const controls = useMemo<ResponsiveToolbarControlItem[]>(
    () => [
      {
        id: "view-mode",
        estimatedWidth: 76,
        overflowPriority: 5,
        render: () => (
          <ToolbarViewToggle
            ariaLabel="账号视图切换"
            onChange={onViewModeChange}
            options={VIEW_OPTIONS}
            value={viewMode}
          />
        ),
      },
      {
        id: "brand",
        activeCount: brandFilter !== "all" ? 1 : 0,
        overflowPriority: 10,
        render: () => (
          <ToolbarSingleSelectDropdown<AccountBrandFilter>
            active={brandFilter !== "all"}
            ariaLabel="Agent 账号品牌筛选"
            icon={<Layers aria-hidden className="size-3.5" />}
            onChange={onBrandChange}
            options={brandOptions}
            value={brandFilter}
          />
        ),
      },
      {
        id: "status",
        activeCount: status !== "all" ? 1 : 0,
        overflowPriority: 20,
        render: () => (
          <ToolbarSingleSelectDropdown<AccountStatusFilter>
            active={status !== "all"}
            ariaLabel="账号状态筛选"
            icon={<Filter aria-hidden className="size-3.5" />}
            onChange={onStatusChange}
            options={statusOptions}
            value={status}
          />
        ),
      },
    ],
    [
      brandFilter,
      brandOptions,
      onBrandChange,
      onStatusChange,
      onViewModeChange,
      status,
      statusOptions,
      viewMode,
    ],
  );

  const actions = useMemo<ResponsiveToolbarActionItem[]>(() => {
    const items: ResponsiveToolbarActionItem[] = [];
    if (onBatchProbe) {
      items.push({
        id: "batch-probe",
        disabled: batchProbing,
        icon: (
          <Sparkles
            aria-hidden
            className={`size-4 ${batchProbing ? "animate-pulse" : ""}`}
          />
        ),
        label: batchProbeLabel,
        onClick: onBatchProbe,
        role: "direct",
        text: batchProbeLabel,
      });
    }
    if (onOpenAcpEngines) {
      items.push({
        id: "acp-engines",
        icon: <ServerCog aria-hidden className="size-4" />,
        label: "ACP 引擎",
        onClick: onOpenAcpEngines,
        role: "direct",
        text: "ACP 引擎",
      });
    }
    items.push({
      id: "refresh",
      icon: <RefreshCw aria-hidden className="size-4" />,
      label: "刷新",
      onClick: onRefresh,
      role: "direct",
      text: "刷新",
    });
    if (onImport) {
      items.push({
        id: "import",
        icon: <Download aria-hidden className="size-4" />,
        label: "外部导入",
        onClick: onImport,
        role: "dialog",
        text: "外部导入",
      });
    }
    if (onAddAccount) {
      items.push({
        id: "add-account",
        icon: <Plus aria-hidden className="size-4" />,
        label: "添加账号",
        onClick: onAddAccount,
        primary: true,
        role: "primary",
        text: "添加账号",
      });
    }
    return items;
  }, [
    batchProbeLabel,
    batchProbing,
    onAddAccount,
    onBatchProbe,
    onImport,
    onOpenAcpEngines,
    onRefresh,
  ]);

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel="Agent 账号与凭证工具栏"
      controls={controls}
      search={{
        ariaLabel: "搜索账号",
        commitDelayMs: 200,
        onChange: (value) => onQueryChange(value),
        placeholder: "搜索显示名 / 邮箱 / 订阅标签",
        value: query,
      }}
    />
  );
}
