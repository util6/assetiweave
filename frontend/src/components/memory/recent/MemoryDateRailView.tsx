import { Calendar, FolderOpen } from "lucide-react";
import { useMemo } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { AppShortcut } from "../../../types";
import type {
  LastSyncNodeAction,
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentProjectView,
  RecentTreeNodeView,
} from "../../../types/memory";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { MemoryNodeCard } from "./MemoryNodeCard";
import { buildNodeLookupMap, groupProjectsByDateRail } from "./recentModel";

export interface MemoryDateRailViewProps {
  appShortcuts?: AppShortcut[];
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  nodeLookup?: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
    projectKey: string,
  ) => void;
  projects: RecentProjectView[];
  selectedDateKey?: string;
  t: Translator;
  updatingNodeId?: string | null;
}

export function MemoryDateRailView({
  appShortcuts = [],
  lastSyncMap,
  nodeLookup: externalNodeLookup,
  onNavigateSession,
  onStatusChange,
  projects,
  selectedDateKey = "all",
  t,
  updatingNodeId,
}: MemoryDateRailViewProps) {
  const days = useMemo(() => {
    const grouped = groupProjectsByDateRail(projects, t);
    if (selectedDateKey === "all") return grouped;
    return grouped.filter((day) => day.dateKey === selectedDateKey);
  }, [projects, selectedDateKey, t]);

  const fallbackLookup = useMemo(
    () => externalNodeLookup ?? buildNodeLookupMap(projects),
    [externalNodeLookup, projects],
  );

  return (
    <div className="flex flex-col gap-6" data-testid="memory-date-rail-view">
      {days.map((day) => (
        <section
          className="flex flex-col gap-3.5"
          data-date-key={day.dateKey}
          key={day.dateKey}
        >
          <header className="flex flex-wrap items-center justify-between gap-2 border-b border-dashed border-theme-card-border/60 pb-2">
            <div className="flex items-center gap-2">
              <span className="grid size-7 shrink-0 place-items-center rounded-xl border border-theme-control-border/70 bg-theme-control/70 text-primary">
                <Calendar size={14} />
              </span>
              <div className="flex items-baseline gap-2">
                {day.relativeLabel && (
                  <span className="text-caption font-semibold uppercase tracking-wide text-primary">
                    {day.relativeLabel}
                  </span>
                )}
                <h3 className="text-title-sm font-semibold text-on-surface">
                  {day.dateTitle}
                </h3>
              </div>
            </div>
            <Badge tone="neutral">
              {t("memory.recent.nodeCountBadge", { count: day.totalNodes })}
            </Badge>
          </header>

          <div className="flex flex-col gap-4">
            {day.projects.map((projectGroup) => (
              <div
                className="flex flex-col gap-2.5"
                key={`${day.dateKey}-${projectGroup.projectKey}`}
              >
                <div className="flex items-center justify-between gap-2 px-1">
                  <div className="flex min-w-0 items-center gap-2">
                    <FolderOpen className="shrink-0 text-primary" size={14} />
                    <TruncatedText
                      as="h4"
                      className="text-body-sm font-semibold text-on-surface-variant"
                    >
                      {projectGroup.projectTitle}
                    </TruncatedText>
                  </div>
                  <span className="font-mono text-caption text-outline">
                    {t("memory.recent.nodeCountBadge", {
                      count: projectGroup.entries.length,
                    })}
                  </span>
                </div>

                <div className="flex flex-col gap-2.5">
                  {projectGroup.entries.map((entry) => (
                    <MemoryNodeCard
                      appShortcuts={appShortcuts}
                      compactTime
                      contextLabel={entry.topicName}
                      highlightUnexplored
                      key={entry.node.id}
                      lastSyncAction={lastSyncMap?.get(entry.node.id) ?? null}
                      node={entry.node}
                      nodeLookup={fallbackLookup}
                      onNavigateSession={onNavigateSession}
                      onStatusChange={
                        onStatusChange
                          ? (targetNode, nextStatus) =>
                              onStatusChange(
                                targetNode,
                                nextStatus,
                                projectGroup.projectKey,
                              )
                          : undefined
                      }
                      showParentContext
                      t={t}
                      updating={updatingNodeId === entry.node.id}
                    />
                  ))}
                </div>
              </div>
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}
