import { Brain } from "lucide-react";
import { useContext, useState, type ReactNode } from "react";
import {
  CollapsibleHeader,
  useCollapsibleHeaderState,
} from "../../components/common/CollapsibleHeader";
import { PageMetrics } from "../../components/common/PageMetrics";
import { MemoryRecallWorkspace } from "../../components/memory/MemoryRecallWorkspace";
import { MemoryRecentWorkspace } from "../../components/memory/MemoryRecentWorkspace";
import type {
  RecentMetricsSummary,
  RecentStatusFilter,
} from "../../components/memory/recent/recentModel";
import { PageHeader } from "../../components/foundation/PageHeader";
import { useI18n } from "../../i18n/I18nProvider";
import { WorkspaceContext } from "../../router/WorkspaceContext";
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
  const [statusFilter, setStatusFilter] = useState<RecentStatusFilter>("all");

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
              setStatusFilter((prev) =>
                prev === "unexplored" ? "all" : "unexplored",
              ),
            tone: "conflict",
            value: recentMetrics.unexploredCount,
          },
          {
            label: t("memory.recent.metricWindow"),
            value: t("memory.recent.metricHoursUnit", {
              hours: recentMetrics.windowHours,
            }),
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
  return (
    <section
      className="flex min-h-0 flex-1 flex-col gap-[var(--app-section-gap)] overflow-hidden px-[var(--app-page-x)] py-[var(--app-page-y)]"
      onScrollCapture={onHeaderScroll}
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
