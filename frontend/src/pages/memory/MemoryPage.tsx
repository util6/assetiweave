import { Brain } from "lucide-react";
import { useState } from "react";
import { PageMetrics } from "../../components/common/PageMetrics";
import { WorkspacePageShell } from "../../components/common/WorkspacePageShell";
import { MemoryRecallWorkspace } from "../../components/memory/MemoryRecallWorkspace";
import { MemoryRecentWorkspace } from "../../components/memory/MemoryRecentWorkspace";
import {
  formatWindowMetricValue,
  type RecentMetricsSummary,
} from "../../components/memory/recent/recentModel";
import { PageHeader } from "../../components/foundation/PageHeader";
import { useI18n } from "../../i18n/I18nProvider";
import { ManualHelpButton } from "../../manuals/ManualHelpButton";
import { useMemoryUiStore } from "../../store/ui/memoryUiStore";
import type { MemoryNavigationTarget } from "../../types/memory";

export function MemoryPage({
  activeSubNavId,
  onManualOpen,
  onNavigate,
}: {
  activeSubNavId: string;
  onManualOpen?: () => void;
  onNavigate?: (target: MemoryNavigationTarget) => void;
}) {
  const { t } = useI18n();
  const isRecall = activeSubNavId === "recall";
  const [recentMetrics, setRecentMetrics] =
    useState<RecentMetricsSummary | null>(null);
  // 筛选条件放在 store 里，切走再回来仍然保留上次的待探索视图。
  const statusFilter = useMemoryUiStore((state) => state.statusFilter);
  const setStatusFilter = useMemoryUiStore((state) => state.setStatusFilter);

  const headerMetrics =
    !isRecall && recentMetrics ? (
      <PageMetrics
        metrics={[
          {
            label: t("memory.recent.metricProjects"),
            value: recentMetrics.projectCount,
          },
          {
            label: t("memory.recent.metricTopics"),
            value: recentMetrics.topicCount,
          },
          {
            active: statusFilter === "unexplored",
            ariaLabel: t("memory.recent.metricUnexploredFilterAria", {
              count: recentMetrics.unexploredCount,
            }),
            label: t("memory.recent.metricUnexplored"),
            onClick: () =>
              setStatusFilter(
                statusFilter === "unexplored" ? "all" : "unexplored",
              ),
            tone: "conflict",
            value: recentMetrics.unexploredCount,
          },
          {
            label: t("memory.recent.metricWindow"),
            value: formatWindowMetricValue(recentMetrics.windowHours, t),
          },
        ]}
      />
    ) : undefined;

  return (
    <WorkspacePageShell
      collapsedTopInset="hairline"
      header={
        <PageHeader
          actions={headerMetrics}
          description={t(
            isRecall
              ? "memory.recall.description"
              : "memory.recent.description",
          )}
          eyebrow={t("memory.page.eyebrow")}
          icon={<Brain size={16} />}
          title={t(isRecall ? "memory.recall.title" : "memory.recent.title")}
          titleAction={
            onManualOpen ? <ManualHelpButton onOpen={onManualOpen} /> : undefined
          }
        />
      }
    >
      {isRecall ? (
        <MemoryRecallWorkspace onNavigate={onNavigate} t={t} />
      ) : (
        <MemoryRecentWorkspace
          onMetricsChange={setRecentMetrics}
          onNavigateSession={onNavigate}
          onStatusFilterChange={setStatusFilter}
          statusFilter={statusFilter}
          t={t}
        />
      )}
    </WorkspacePageShell>
  );
}
