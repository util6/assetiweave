import clsx from "clsx";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  GitBranch,
  History,
  Layers,
  Loader2,
} from "lucide-react";
import { useMemo, useState } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import type { AppShortcut } from "../../types";
import type {
  LastSyncNodeAction,
  MemoryNavigationTarget,
  MemoryNodeStatus,
  MemoryProjectStateView,
  RecentProjectView,
  RecentTopicView,
  RecentTreeNodeView,
} from "../../types/memory";
import { abbreviateHomePath } from "../../utils/path";
import { Badge } from "../foundation/Badge";
import { Panel } from "../foundation/Panel";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { MemoryNodeCard } from "./recent/MemoryNodeCard";
import {
  buildNodeLookupMap,
  buildTreeHierarchy,
  filterRecentProjects,
  parseNodeAnchor,
  projectStateToRecentProjectView,
  type NodeAnchor,
  type RecentStatusFilter,
  type TreeHierarchyNode,
} from "./recent/recentModel";

export { buildTreeHierarchy, parseNodeAnchor };
export type {
  NodeAnchor,
  TreeHierarchyNode,
  TreeHierarchyNode as HierarchyNode,
};

export interface RecentTopicTreeProps {
  appShortcuts?: AppShortcut[];
  expandedHistorySlugs?: Set<string>;
  fullProjectStates?: Record<string, MemoryProjectStateView | null>;
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  loadingProjectSlugs?: Set<string>;
  nodeLookup?: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
    projectKey: string,
  ) => void;
  onToggleProjectHistory?: (projectKey: string) => void;
  project?: RecentProjectView;
  projects?: RecentProjectView[];
  searchQuery?: string;
  selectedTopicKey?: string;
  showProjectHistoryAction?: boolean;
  statusFilter?: RecentStatusFilter;
  t: Translator;
  updatingNodeId?: string | null;
}

export function RecentTopicTree({
  appShortcuts = [],
  expandedHistorySlugs,
  fullProjectStates,
  lastSyncMap,
  loadingProjectSlugs,
  nodeLookup: externalNodeLookup,
  onNavigateSession,
  onStatusChange,
  onToggleProjectHistory,
  project,
  projects,
  searchQuery = "",
  selectedTopicKey = "all",
  showProjectHistoryAction = true,
  statusFilter = "all",
  t,
  updatingNodeId,
}: RecentTopicTreeProps) {
  const effectiveProjects = useMemo<RecentProjectView[]>(() => {
    if (projects) return projects;
    if (project) return [project];
    return [];
  }, [project, projects]);

  const fallbackLookup = useMemo(
    () => externalNodeLookup ?? buildNodeLookupMap(effectiveProjects),
    [effectiveProjects, externalNodeLookup],
  );

  return (
    <div className="flex flex-col gap-5" data-testid="recent-topic-tree">
      {effectiveProjects.map((item, index) => (
        <ProjectTopicTreePanel
          appShortcuts={appShortcuts}
          expandedHistory={expandedHistorySlugs?.has(item.projectKey) ?? false}
          fullState={fullProjectStates?.[item.projectKey]}
          key={item.projectKey || item.projectTitle || String(index)}
          lastSyncMap={lastSyncMap}
          loadingHistory={loadingProjectSlugs?.has(item.projectKey) ?? false}
          nodeLookup={fallbackLookup}
          onNavigateSession={onNavigateSession}
          onStatusChange={onStatusChange}
          onToggleProjectHistory={
            showProjectHistoryAction ? onToggleProjectHistory : undefined
          }
          project={item}
          searchQuery={searchQuery}
          selectedTopicKey={selectedTopicKey}
          statusFilter={statusFilter}
          t={t}
          updatingNodeId={updatingNodeId}
        />
      ))}
    </div>
  );
}

function ProjectTopicTreePanel({
  appShortcuts,
  expandedHistory,
  fullState,
  lastSyncMap,
  loadingHistory,
  nodeLookup,
  onNavigateSession,
  onStatusChange,
  onToggleProjectHistory,
  project,
  searchQuery,
  selectedTopicKey,
  statusFilter,
  t,
  updatingNodeId,
}: {
  appShortcuts: AppShortcut[];
  expandedHistory: boolean;
  fullState?: MemoryProjectStateView | null;
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  loadingHistory: boolean;
  nodeLookup: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
    projectKey: string,
  ) => void;
  onToggleProjectHistory?: (projectKey: string) => void;
  project: RecentProjectView;
  searchQuery: string;
  selectedTopicKey: string;
  statusFilter: RecentStatusFilter;
  t: Translator;
  updatingNodeId?: string | null;
}) {
  const effectiveProject = useMemo(() => {
    if (!expandedHistory || !fullState) {
      return project;
    }
    const converted = projectStateToRecentProjectView(fullState, project);
    const trimmed = searchQuery.trim();
    if (!trimmed && statusFilter === "all") {
      return converted;
    }
    const filtered = filterRecentProjects([converted], {
      projectKey: "all",
      query: trimmed,
      statusFilter,
    });
    return filtered[0] ?? { ...converted, topics: [] };
  }, [expandedHistory, fullState, project, searchQuery, statusFilter]);

  const effectiveTopics = useMemo(() => {
    const allTopics = effectiveProject.topics ?? [];
    if (selectedTopicKey === "all") return allTopics;
    if (selectedTopicKey.startsWith("project:")) {
      const targetProjectKey = selectedTopicKey.slice("project:".length);
      return project.projectKey === targetProjectKey ? allTopics : [];
    }
    return allTopics.filter(
      (topic) => `${project.projectKey}::${topic.topicId}` === selectedTopicKey,
    );
  }, [effectiveProject.topics, project.projectKey, selectedTopicKey]);

  const mergedLookup = useMemo(() => {
    if (!expandedHistory || !fullState) return nodeLookup;
    const next = new Map(nodeLookup);
    for (const topic of effectiveProject.topics ?? []) {
      for (const node of topic.nodes) {
        next.set(node.id, node);
      }
    }
    return next;
  }, [effectiveProject.topics, expandedHistory, fullState, nodeLookup]);

  if (effectiveTopics.length === 0) {
    return null;
  }

  const totalNodes = effectiveTopics.reduce(
    (sum, topic) => sum + topic.nodes.length,
    0,
  );
  const unexploredCount = effectiveTopics.reduce(
    (sum, topic) =>
      sum + topic.nodes.filter((node) => node.status === "unexplored").length,
    0,
  );
  const watermarkCount =
    "watermarkCount" in effectiveProject &&
    typeof effectiveProject.watermarkCount === "number"
      ? effectiveProject.watermarkCount
      : fullState?.watermarkCount;

  return (
    <section
      className="flex flex-col gap-3.5"
      data-project-slug={project.projectKey}
    >
      <header className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-theme-card-border/65 bg-theme-card-header/45 px-4 py-3">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border/70 bg-theme-control/75 text-primary">
            <FolderOpen size={15} />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <TruncatedText
                as="h3"
                className="text-title-sm font-semibold text-on-surface"
              >
                {effectiveProject.projectTitle}
              </TruncatedText>
              <Badge tone="neutral">
                {effectiveTopics.length} {t("memory.recent.topics")}
              </Badge>
              <Badge tone="neutral">
                {t("memory.recent.nodeCountBadge", { count: totalNodes })}
              </Badge>
              {unexploredCount > 0 && (
                <Badge tone="conflict">
                  {t("memory.recent.unexploredCountBadge", {
                    count: unexploredCount,
                  })}
                </Badge>
              )}
              {watermarkCount != null && (
                <span className="rounded-full border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-0.5 font-mono text-caption text-on-surface-muted">
                  {t("memory.recent.watermarkSessions", {
                    count: watermarkCount,
                  })}
                </span>
              )}
            </div>
            {effectiveProject.projectPath && (
              <TruncatedText
                as="p"
                className="mt-0.5 font-mono text-caption text-outline"
              >
                {abbreviateHomePath(effectiveProject.projectPath)}
              </TruncatedText>
            )}
          </div>
        </div>

        {onToggleProjectHistory && (
          <Button
            aria-expanded={expandedHistory}
            disabled={loadingHistory}
            onClick={() => onToggleProjectHistory(project.projectKey)}
            size="sm"
            type="button"
            variant={expandedHistory ? "secondary" : "outline"}
          >
            {loadingHistory ? (
              <Loader2 className="animate-spin" size={14} />
            ) : (
              <History size={14} />
            )}
            <span>
              {loadingHistory
                ? t("memory.recent.projectHistoryLoading")
                : expandedHistory
                  ? t("memory.recent.projectHistoryHide")
                  : t("memory.recent.projectHistoryShow")}
            </span>
          </Button>
        )}
      </header>

      {expandedHistory && (
        <Panel padding="sm" variant="inset">
          <p className="text-caption text-on-surface-variant">
            {loadingHistory
              ? t("memory.recent.projectHistoryLoading")
              : fullState
                ? t("memory.recent.projectHistoryBanner", {
                    watermark: fullState.watermarkCount,
                  })
                : t("memory.recent.projectHistoryEmpty")}
          </p>
        </Panel>
      )}

      <div className="flex flex-col gap-5">
        {effectiveTopics.map((topic) => (
          <TopicBranchSection
            appShortcuts={appShortcuts}
            key={topic.topicId}
            lastSyncMap={lastSyncMap}
            nodeLookup={mergedLookup}
            onNavigateSession={onNavigateSession}
            onStatusChange={
              onStatusChange
                ? (node, nextStatus) =>
                    onStatusChange(node, nextStatus, project.projectKey)
                : undefined
            }
            t={t}
            topic={topic}
            updatingNodeId={updatingNodeId}
          />
        ))}
      </div>
    </section>
  );
}

function TopicBranchSection({
  appShortcuts,
  lastSyncMap,
  nodeLookup,
  onNavigateSession,
  onStatusChange,
  t,
  topic,
  updatingNodeId,
}: {
  appShortcuts: AppShortcut[];
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  nodeLookup: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
  ) => void;
  t: Translator;
  topic: RecentTopicView;
  updatingNodeId?: string | null;
}) {
  const [collapsed, setCollapsed] = useState(false);
  const hierarchy = useMemo(
    () => buildTreeHierarchy(topic.nodes),
    [topic.nodes],
  );
  const topicUnexplored = topic.nodes.filter(
    (node) => node.status === "unexplored",
  ).length;

  return (
    <section className="flex flex-col gap-3" data-topic-id={topic.topicId}>
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-dashed border-theme-card-border/55 pb-2">
        <button
          aria-expanded={!collapsed}
          className="inline-flex min-w-0 items-center gap-2 rounded-xl px-1.5 py-1 text-left transition-colors hover:bg-theme-control-hover/65 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
          onClick={() => setCollapsed((prev) => !prev)}
          type="button"
        >
          <span className="text-outline">
            {collapsed ? <ChevronRight size={15} /> : <ChevronDown size={15} />}
          </span>
          <Layers className="shrink-0 text-primary" size={14} />
          <TruncatedText
            as="h4"
            className="text-body-sm font-semibold text-on-surface"
          >
            {topic.topic}
          </TruncatedText>
        </button>

        <div className="flex items-center gap-1.5">
          {topicUnexplored > 0 && (
            <Badge tone="conflict">
              <GitBranch className="mr-1" size={11} />
              {t("memory.recent.unexploredCountBadge", {
                count: topicUnexplored,
              })}
            </Badge>
          )}
          <span className="font-mono text-caption text-outline">
            {t("memory.recent.nodeCountBadge", { count: topic.nodes.length })}
          </span>
        </div>
      </div>

      {!collapsed && (
        <div className="flex flex-col gap-3">
          {hierarchy.map((branch) => (
            <TreeBranchNode
              appShortcuts={appShortcuts}
              branch={branch}
              key={branch.id}
              lastSyncMap={lastSyncMap}
              nodeLookup={nodeLookup}
              onNavigateSession={onNavigateSession}
              onStatusChange={onStatusChange}
              t={t}
              updatingNodeId={updatingNodeId}
            />
          ))}
        </div>
      )}
    </section>
  );
}

function TreeBranchNode({
  appShortcuts,
  branch,
  lastSyncMap,
  nodeLookup,
  onNavigateSession,
  onStatusChange,
  t,
  updatingNodeId,
}: {
  appShortcuts: AppShortcut[];
  branch: TreeHierarchyNode;
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  nodeLookup: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
  ) => void;
  t: Translator;
  updatingNodeId?: string | null;
}) {
  const { children, depth } = branch;

  return (
    <div
      className={clsx(
        "flex flex-col gap-2.5",
        depth > 0 &&
          depth <= 4 &&
          "ml-3 border-l-2 border-theme-card-border/60 pl-4",
      )}
      data-depth={depth}
    >
      <MemoryNodeCard
        appShortcuts={appShortcuts}
        highlightUnexplored
        lastSyncAction={lastSyncMap?.get(branch.id) ?? null}
        node={branch}
        nodeLookup={nodeLookup}
        onNavigateSession={onNavigateSession}
        onStatusChange={onStatusChange}
        showParentContext
        t={t}
        updating={updatingNodeId === branch.id}
      />

      {children.length > 0 && (
        <div className="flex flex-col gap-2.5">
          {children.map((child) => (
            <TreeBranchNode
              appShortcuts={appShortcuts}
              branch={child}
              key={child.id}
              lastSyncMap={lastSyncMap}
              nodeLookup={nodeLookup}
              onNavigateSession={onNavigateSession}
              onStatusChange={onStatusChange}
              t={t}
              updatingNodeId={updatingNodeId}
            />
          ))}
        </div>
      )}
    </div>
  );
}
