import { Brain } from "lucide-react";
import {
  useCallback,
  useContext,
  useState,
  type ReactNode,
  type UIEvent,
} from "react";
import {
  CollapsibleHeader,
  useCollapsibleHeaderState,
} from "../../components/common/CollapsibleHeader";
import { PageMetrics } from "../../components/common/PageMetrics";
import { isPrimaryScrollTarget } from "../../components/common/scrollTargets";
import { MemoryRecallWorkspace } from "../../components/memory/MemoryRecallWorkspace";
import { MemoryRecentWorkspace } from "../../components/memory/MemoryRecentWorkspace";
import {
  formatWindowMetricValue,
  type RecentMetricsSummary,
  type RecentStatusFilter,
} from "../../components/memory/recent/recentModel";
import { PageHeader } from "../../components/foundation/PageHeader";
import { useI18n } from "../../i18n/I18nProvider";
import { WorkspaceContext } from "../../router/WorkspaceContext";
import { useMemoryUiStore } from "../../store/ui/memoryUiStore";
import type { AppShortcut } from "../../types";
import type { MemoryNavigationTarget } from "../../types/memory";

export function MemoryPage({
  activeSubNavId,
  appShortcuts: propAppShortcuts,
  onNavigate,
}: {
  activeSubNavId: string;
  appShortcuts?: AppShortcut[];
  onNavigate?: (target: MemoryNavigationTarget) => void;
}) {
  const { t } = useI18n();
  const workspace = useContext(WorkspaceContext);
  const appShortcuts =
    propAppShortcuts ?? workspace?.catalog.appShortcuts ?? [];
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
    <MemoryWorkspacePage
      actions={headerMetrics}
      description={t(
        isRecall ? "memory.recall.description" : "memory.recent.description",
      )}
      title={t(isRecall ? "memory.recall.title" : "memory.recent.title")}
    >
      {isRecall ? (
        <MemoryRecallWorkspace onNavigate={onNavigate} t={t} />
      ) : (
        <MemoryRecentWorkspace
          appShortcuts={appShortcuts}
          onMetricsChange={setRecentMetrics}
          onNavigateSession={onNavigate}
          onStatusFilterChange={setStatusFilter}
          statusFilter={statusFilter}
          t={t}
        />
      )}
    </MemoryWorkspacePage>
  );
}

function MemoryWorkspacePage({
  actions,
  children,
  description,
  title,
}: {
  actions?: ReactNode;
  children: ReactNode;
  description: string;
  title: string;
}) {
  const { t } = useI18n();
  const { visible: headerVisible, onScroll: onHeaderScroll } =
    useCollapsibleHeaderState();
  // 捕获阶段会收到侧边栏等所有后代滚动容器的事件，只让主滚动面板驱动页头。
  const handleScrollCapture = useCallback(
    (event: UIEvent<HTMLElement>) => {
      const target = event.target;
      if (target === event.currentTarget || !isPrimaryScrollTarget(target)) {
        return;
      }
      onHeaderScroll({ currentTarget: target });
    },
    [onHeaderScroll],
  );
  return (
    <section
      className="flex min-h-0 flex-1 flex-col gap-[var(--app-section-gap)] overflow-hidden px-[var(--app-page-x)] py-[var(--app-page-y)]"
      onScrollCapture={handleScrollCapture}
    >
      <CollapsibleHeader visible={headerVisible}>
        <PageHeader
          actions={actions}
          description={description}
          eyebrow={t("memory.page.eyebrow")}
          icon={<Brain size={16} />}
          title={title}
        />
      </CollapsibleHeader>
      {children}
    </section>
  );
}
