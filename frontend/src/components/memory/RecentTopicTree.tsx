import { useCallback, useMemo, useState } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import type { AppShortcut } from "../../types";
import type {
  LastSyncNodeAction,
  MemoryNavigationTarget,
  MemoryNodeStatus,
  MemoryProjectStateView,
  RecentProjectView,
  RecentTreeNodeView,
} from "../../types/memory";
import { MemoryStreamRowItem } from "./recent/MemoryStreamRowItem";
import { projectRecentTopicStreamRows } from "./recent/memoryStreamProjection";
import {
  buildTreeHierarchy,
  parseNodeAnchor,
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
  collapsedTopicKeys?: ReadonlySet<string>;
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
  onToggleTopicCollapse?: (topicKey: string) => void;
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
  collapsedTopicKeys: controlledCollapsedKeys,
  expandedHistorySlugs,
  fullProjectStates,
  lastSyncMap,
  loadingProjectSlugs,
  nodeLookup: externalNodeLookup,
  onNavigateSession,
  onStatusChange,
  onToggleProjectHistory,
  onToggleTopicCollapse,
  project,
  projects,
  searchQuery = "",
  selectedTopicKey = "all",
  showProjectHistoryAction = true,
  statusFilter = "all",
  t,
  updatingNodeId,
}: RecentTopicTreeProps) {
  const [localCollapsedKeys, setLocalCollapsedKeys] = useState<Set<string>>(
    () => new Set(),
  );

  const effectiveCollapsedKeys = controlledCollapsedKeys ?? localCollapsedKeys;

  const handleToggleTopic = useCallback(
    (topicKey: string) => {
      if (onToggleTopicCollapse) {
        onToggleTopicCollapse(topicKey);
        return;
      }
      setLocalCollapsedKeys((prev) => {
        const next = new Set(prev);
        if (next.has(topicKey)) {
          next.delete(topicKey);
        } else {
          next.add(topicKey);
        }
        return next;
      });
    },
    [onToggleTopicCollapse],
  );

  const effectiveProjects = useMemo<RecentProjectView[]>(() => {
    if (projects) return projects;
    if (project) return [project];
    return [];
  }, [project, projects]);

  const rows = useMemo(
    () =>
      projectRecentTopicStreamRows({
        projects: effectiveProjects,
        selectedTopicKey,
        expandedHistorySlugs,
        fullProjectStates,
        loadingProjectSlugs,
        collapsedTopicKeys: effectiveCollapsedKeys,
        searchQuery,
        statusFilter,
        nodeLookup: externalNodeLookup,
        lastSyncMap,
      }),
    [
      effectiveCollapsedKeys,
      effectiveProjects,
      expandedHistorySlugs,
      externalNodeLookup,
      fullProjectStates,
      lastSyncMap,
      loadingProjectSlugs,
      searchQuery,
      selectedTopicKey,
      statusFilter,
    ],
  );

  return (
    <div className="flex flex-col gap-3" data-testid="recent-topic-tree">
      {rows.map((row) => (
        <MemoryStreamRowItem
          appShortcuts={appShortcuts}
          key={row.key}
          onNavigateSession={onNavigateSession}
          onStatusChange={onStatusChange}
          onToggleProjectHistory={onToggleProjectHistory}
          onToggleTopicCollapse={handleToggleTopic}
          row={row}
          showProjectHistoryAction={showProjectHistoryAction}
          t={t}
          updatingNodeId={updatingNodeId}
        />
      ))}
    </div>
  );
}
