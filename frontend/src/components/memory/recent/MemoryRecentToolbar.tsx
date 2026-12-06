import { Filter, FolderOpen, RefreshCw, Sparkles } from "lucide-react";
import type { ComponentProps } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  DataToolbar,
  DebouncedToolbarSearch,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarSingleSelectDropdown,
} from "../../common/DataToolbar";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import type { RecentStatusFilter, RecentViewMode } from "./recentModel";

export interface MemoryRecentToolbarProps {
  isMemoryTaskRunning: boolean;
  loading: boolean;
  onGenerateNow: () => void;
  onReslice: () => void;
  onSearchChange: (next: string) => void;
  onSelectProjectKey: (nextProj: string) => void;
  onSelectView: (id: RecentViewMode) => void;
  onStatusFilterChange: (next: RecentStatusFilter) => void;
  projectOptions: ComponentProps<
    typeof ToolbarSingleSelectDropdown<string>
  >["options"];
  reslicing: boolean;
  searchQuery: string;
  selectedProjectKey: string;
  statusFilter: RecentStatusFilter;
  statusOptions: ComponentProps<
    typeof ToolbarSingleSelectDropdown<RecentStatusFilter>
  >["options"];
  t: Translator;
  view: RecentViewMode;
  viewTabs: PillTabItem<RecentViewMode>[];
}

export function MemoryRecentToolbar({
  isMemoryTaskRunning,
  loading,
  onGenerateNow,
  onReslice,
  onSearchChange,
  onSelectProjectKey,
  onSelectView,
  onStatusFilterChange,
  projectOptions,
  reslicing,
  searchQuery,
  selectedProjectKey,
  statusFilter,
  statusOptions,
  t,
  view,
  viewTabs,
}: MemoryRecentToolbarProps) {
  return (
    <DataToolbar
      actions={
        <ToolbarCluster
          ariaLabel={t("memory.recent.toolbarLabel")}
          className="flex-wrap justify-end"
        >
          <DebouncedToolbarSearch
            className="w-52 min-w-0 sm:w-56"
            commitDelayMs={150}
            commitImmediatelyWhen={(next) => next.trim().length === 0}
            onChange={onSearchChange}
            placeholder={t("memory.recent.searchPlaceholder")}
            value={searchQuery}
          />
          <ToolbarActionButton
            disabled={reslicing || loading}
            icon={
              <RefreshCw
                className={reslicing ? "animate-spin" : undefined}
                size={15}
              />
            }
            label={t("memory.recent.resliceTitle")}
            onClick={onReslice}
            text={t("memory.recent.reslice")}
          />
          <ToolbarActionButton
            disabled={isMemoryTaskRunning}
            icon={
              <Sparkles
                className={isMemoryTaskRunning ? "animate-pulse" : undefined}
                size={15}
              />
            }
            label={
              isMemoryTaskRunning
                ? t("memory.recent.generating")
                : t("memory.recent.triggerGenerate")
            }
            onClick={onGenerateNow}
            primary
            text={
              isMemoryTaskRunning
                ? t("memory.recent.generating")
                : t("memory.recent.triggerGenerate")
            }
          />
        </ToolbarCluster>
      }
      ariaLabel={t("memory.recent.toolbarLabel")}
      className="relative z-30"
      leading={
        <ToolbarCluster
          ariaLabel={t("memory.recent.viewToggleLabel")}
          className="flex-wrap"
        >
          <PillTabs
            activeId={view}
            ariaLabel={t("memory.recent.viewToggleLabel")}
            items={viewTabs}
            onSelect={onSelectView}
            size="sm"
          />
          <ToolbarSingleSelectDropdown
            ariaLabel={t("memory.recent.filterStatusAll")}
            icon={<Filter size={14} />}
            onChange={onStatusFilterChange}
            options={statusOptions}
            value={statusFilter}
          />
          <ToolbarSingleSelectDropdown
            ariaLabel={t("memory.recent.filterProjectAria")}
            icon={<FolderOpen size={14} />}
            onChange={onSelectProjectKey}
            options={projectOptions}
            value={selectedProjectKey}
          />
        </ToolbarCluster>
      }
    />
  );
}
