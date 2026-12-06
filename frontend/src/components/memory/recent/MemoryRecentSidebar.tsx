import clsx from "clsx";
import { Calendar, FolderOpen, History, Layers, Loader2 } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { RecentProjectView } from "../../../types/memory";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { RenderSafeScrollSurface } from "../../common/rendering";
import { Tooltip, TooltipContent, TooltipTrigger } from "../../ui/tooltip";
import type { DateRailDayGroup, RecentViewMode } from "./recentModel";

export interface MemoryRecentSidebarProps {
  dateGroups: DateRailDayGroup[];
  expandedHistorySlugs: Set<string>;
  loadingProjectSlugs: Set<string>;
  onSelectDateKey: (dateKey: string) => void;
  onSelectTopicKey: (topicKey: string) => void;
  onToggleProjectHistory: (projectKey: string) => void;
  selectedDateKey: string;
  selectedTopicKey: string;
  sidebarProjects: RecentProjectView[];
  t: Translator;
  totalVisibleNodes: number;
  view: RecentViewMode;
}

export function MemoryRecentSidebar({
  dateGroups,
  expandedHistorySlugs,
  loadingProjectSlugs,
  onSelectDateKey,
  onSelectTopicKey,
  onToggleProjectHistory,
  selectedDateKey,
  selectedTopicKey,
  sidebarProjects,
  t,
  totalVisibleNodes,
  view,
}: MemoryRecentSidebarProps) {
  return (
    <Panel
      className="flex h-full min-h-0 flex-col overflow-hidden"
      padding="none"
      variant="default"
    >
      <header className="flex items-center justify-between gap-2 border-b border-theme-card-border/70 bg-theme-card-header/45 px-4 py-3">
        <div className="flex items-center gap-2 text-caption font-semibold text-on-surface-variant">
          {view === "project" ? <Layers size={14} /> : <Calendar size={14} />}
          <span>
            {view === "project"
              ? t("memory.recent.leftTreeTitle")
              : t("memory.recent.leftTimelineTitle")}
          </span>
        </div>
        <span className="font-mono text-caption text-outline">
          {totalVisibleNodes}
        </span>
      </header>

      <RenderSafeScrollSurface className="min-h-0 flex-1 p-2.5" tabIndex={0}>
        {view === "project" ? (
          <div className="flex flex-col gap-2">
            <Button
              className={clsx(
                "h-9 w-full justify-between rounded-xl px-2.5 text-caption",
                selectedTopicKey === "all" &&
                  "border border-theme-nav-active-border/50 bg-theme-nav-active/75 text-theme-nav-active-fg shadow-[var(--theme-shadow-control-inset)]",
              )}
              onClick={() => onSelectTopicKey("all")}
              size="sm"
              type="button"
              variant={selectedTopicKey === "all" ? "secondary" : "ghost"}
            >
              <span className="flex min-w-0 items-center gap-2">
                <span className="size-2 shrink-0 rounded-full bg-primary" />
                <TruncatedText className="font-semibold">
                  {t("memory.recent.allTopics")}
                </TruncatedText>
              </span>
              <Badge tone="neutral">{totalVisibleNodes}</Badge>
            </Button>

            {sidebarProjects.map((project) => {
              const projectTopics = project.topics ?? [];
              const isExpanded = expandedHistorySlugs.has(project.projectKey);
              const isLoadingHistory = loadingProjectSlugs.has(
                project.projectKey,
              );
              const projectSelectionKey = `project:${project.projectKey}`;
              const isProjectSelected =
                selectedTopicKey === projectSelectionKey;
              const historyActionLabel = isLoadingHistory
                ? t("memory.recent.projectHistoryLoading")
                : isExpanded
                  ? t("memory.recent.projectHistoryHide")
                  : t("memory.recent.projectHistoryShow");

              return (
                <div
                  className="flex flex-col gap-1 pt-1"
                  key={project.projectKey}
                >
                  <div className="flex items-center justify-between gap-1 px-1">
                    <Button
                      className={clsx(
                        "h-8 min-w-0 flex-1 justify-start gap-2 rounded-xl px-2 text-left text-caption font-semibold",
                        isProjectSelected
                          ? "bg-theme-nav-active/70 text-theme-nav-active-fg"
                          : "text-on-surface",
                      )}
                      onClick={() => onSelectTopicKey(projectSelectionKey)}
                      size="sm"
                      type="button"
                      variant="ghost"
                    >
                      <FolderOpen className="shrink-0 text-primary" size={13} />
                      <TruncatedText>{project.projectTitle}</TruncatedText>
                    </Button>

                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          aria-expanded={isExpanded}
                          aria-label={historyActionLabel}
                          className="shrink-0 rounded-xl"
                          disabled={isLoadingHistory}
                          onClick={() =>
                            onToggleProjectHistory(project.projectKey)
                          }
                          size="icon-sm"
                          type="button"
                          variant={isExpanded ? "secondary" : "ghost"}
                        >
                          {isLoadingHistory ? (
                            <Loader2 className="animate-spin" size={14} />
                          ) : (
                            <History size={14} />
                          )}
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>{historyActionLabel}</TooltipContent>
                    </Tooltip>
                  </div>

                  <div className="flex flex-col gap-0.5 pl-2.5">
                    {projectTopics.map((topic) => {
                      const topicKey = `${project.projectKey}::${topic.topicId}`;
                      const isSelected = selectedTopicKey === topicKey;
                      const topicUnexplored = topic.nodes.filter(
                        (node) => node.status === "unexplored",
                      ).length;

                      return (
                        <Button
                          className={clsx(
                            "h-8 w-full justify-between gap-2 rounded-xl px-2.5 text-left text-caption",
                            isSelected
                              ? "border border-theme-nav-active-border/50 bg-theme-card text-on-surface shadow-[var(--theme-shadow-control-inset)]"
                              : "text-on-surface-variant",
                          )}
                          key={topicKey}
                          onClick={() => onSelectTopicKey(topicKey)}
                          size="sm"
                          type="button"
                          variant={isSelected ? "outline" : "ghost"}
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span
                              className={clsx(
                                "size-2 shrink-0 rounded-full",
                                topicUnexplored > 0
                                  ? "bg-status-conflict"
                                  : "bg-status-create",
                              )}
                            />
                            <TruncatedText className="font-medium">
                              {topic.topic}
                            </TruncatedText>
                          </span>
                          <span
                            className={clsx(
                              "shrink-0 font-mono text-caption",
                              topicUnexplored > 0
                                ? "font-semibold text-status-conflict"
                                : "text-outline",
                            )}
                          >
                            {topic.nodes.length}
                          </span>
                        </Button>
                      );
                    })}
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div className="flex flex-col gap-1">
            <Button
              className={clsx(
                "h-9 w-full justify-between rounded-xl px-2.5 text-caption",
                selectedDateKey === "all" &&
                  "border border-theme-nav-active-border/50 bg-theme-nav-active/75 text-theme-nav-active-fg shadow-[var(--theme-shadow-control-inset)]",
              )}
              onClick={() => onSelectDateKey("all")}
              size="sm"
              type="button"
              variant={selectedDateKey === "all" ? "secondary" : "ghost"}
            >
              <span className="flex min-w-0 items-center gap-2">
                <span className="size-2 shrink-0 rounded-full bg-status-update" />
                <TruncatedText className="font-semibold">
                  {t("memory.recent.allDates")}
                </TruncatedText>
              </span>
              <Badge tone="neutral">{totalVisibleNodes}</Badge>
            </Button>

            {dateGroups.map((day) => {
              const isSelected = selectedDateKey === day.dateKey;
              const dayUnexplored = day.projects.reduce(
                (sum, proj) =>
                  sum +
                  proj.entries.filter((e) => e.node.status === "unexplored")
                    .length,
                0,
              );
              const label = day.relativeLabel
                ? `${day.relativeLabel} · ${day.dateTitle}`
                : day.dateTitle;

              return (
                <Button
                  className={clsx(
                    "h-8 w-full justify-between gap-2 rounded-xl px-2.5 text-left text-caption",
                    isSelected
                      ? "border border-theme-nav-active-border/50 bg-theme-card text-on-surface shadow-[var(--theme-shadow-control-inset)]"
                      : "text-on-surface-variant",
                  )}
                  key={day.dateKey}
                  onClick={() => onSelectDateKey(day.dateKey)}
                  size="sm"
                  type="button"
                  variant={isSelected ? "outline" : "ghost"}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span
                      className={clsx(
                        "size-2 shrink-0 rounded-full",
                        dayUnexplored > 0
                          ? "bg-status-conflict"
                          : "bg-status-create",
                      )}
                    />
                    <TruncatedText className="font-medium">
                      {label}
                    </TruncatedText>
                  </span>
                  <span className="shrink-0 font-mono text-caption text-outline">
                    {day.totalNodes}
                  </span>
                </Button>
              );
            })}
          </div>
        )}
      </RenderSafeScrollSurface>
    </Panel>
  );
}
