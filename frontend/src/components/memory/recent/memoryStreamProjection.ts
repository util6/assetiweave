import type { Translator } from "../../../i18n/I18nProvider";
import type {
  LastSyncNodeAction,
  MemoryProjectStateView,
  RecentProjectView,
  RecentTopicView,
  RecentTreeNodeView,
} from "../../../types/memory";
import {
  buildNodeLookupMap,
  buildTreeHierarchy,
  filterRecentProjects,
  groupProjectsByDateRail,
  projectStateToRecentProjectView,
  type RecentKindFilter,
  type RecentStatusFilter,
  type TreeHierarchyNode,
} from "./recentModel";

export type MemoryStreamRow =
  | {
      kind: "project-header";
      key: `project:${string}`;
      project: RecentProjectView;
      topicCount: number;
      totalNodes: number;
      unexploredCount: number;
      watermarkCount?: number;
      expandedHistory: boolean;
      loadingHistory: boolean;
    }
  | {
      kind: "project-history-banner";
      key: `project-banner:${string}`;
      projectKey: string;
      loadingHistory: boolean;
      watermarkCount?: number | null;
      hasFullState: boolean;
    }
  | {
      kind: "topic-header";
      key: `topic:${string}::${string}`;
      topicKey: `${string}::${string}`;
      projectKey: string;
      topic: RecentTopicView;
      collapsed: boolean;
      unexploredCount: number;
    }
  | {
      kind: "project-node";
      key: `node:${string}::${string}::${string}`;
      projectKey: string;
      projectTitle: string;
      projectPath: string | null;
      topicName: string;
      node: RecentTreeNodeView;
      depth: number;
      lastSyncAction: LastSyncNodeAction | null;
      nodeLookup: Map<string, RecentTreeNodeView>;
    }
  | {
      kind: "date-header";
      key: `date:${string}`;
      dateKey: string;
      dateTitle: string;
      relativeLabel?: string;
      totalNodes: number;
    }
  | {
      kind: "date-project-header";
      key: `date-project:${string}::${string}`;
      dateKey: string;
      projectKey: string;
      projectTitle: string;
      entryCount: number;
    }
  | {
      kind: "date-node";
      key: `date-node:${string}::${string}::${string}`;
      projectKey: string;
      projectTitle: string;
      projectPath: string | null;
      topicName: string;
      node: RecentTreeNodeView;
      lastSyncAction: LastSyncNodeAction | null;
      nodeLookup: Map<string, RecentTreeNodeView>;
    };

export function flattenTreeHierarchy(
  branches: TreeHierarchyNode[],
): TreeHierarchyNode[] {
  const flattened: TreeHierarchyNode[] = [];
  const visit = (branch: TreeHierarchyNode) => {
    flattened.push(branch);
    for (const child of branch.children) {
      visit(child);
    }
  };
  for (const branch of branches) {
    visit(branch);
  }
  return flattened;
}

export interface ProjectRecentTopicStreamInput {
  projects: RecentProjectView[];
  selectedTopicKey?: string;
  expandedHistorySlugs?: ReadonlySet<string>;
  fullProjectStates?: Record<string, MemoryProjectStateView | null>;
  loadingProjectSlugs?: ReadonlySet<string>;
  collapsedTopicKeys?: ReadonlySet<string>;
  searchQuery?: string;
  statusFilter?: RecentStatusFilter;
  kindFilter?: RecentKindFilter;
  nodeLookup?: Map<string, RecentTreeNodeView>;
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  onlyLastSync?: boolean;
  lastSyncNodeIds?: Set<string>;
}

export function resolveExpandedRecentProject(
  project: RecentProjectView,
  {
    expandedHistory,
    fullState,
    kindFilter = "all",
    searchQuery = "",
    statusFilter = "all",
    onlyLastSync = false,
    lastSyncNodeIds,
  }: {
    expandedHistory: boolean;
    fullState?: MemoryProjectStateView | null;
    kindFilter?: RecentKindFilter;
    searchQuery?: string;
    statusFilter?: RecentStatusFilter;
    onlyLastSync?: boolean;
    lastSyncNodeIds?: Set<string>;
  },
): RecentProjectView {
  if (!expandedHistory || !fullState) {
    return project;
  }
  const converted = projectStateToRecentProjectView(fullState, project);
  const trimmed = searchQuery.trim();
  if (!trimmed && statusFilter === "all" && kindFilter === "all" && !onlyLastSync) {
    return converted;
  }
  const filtered = filterRecentProjects([converted], {
    kindFilter,
    lastSyncNodeIds,
    onlyLastSync,
    projectKey: "all",
    query: trimmed,
    statusFilter,
  });
  return filtered[0] ?? { ...converted, topics: [] };
}

export function projectRecentTopicStreamRows({
  projects,
  selectedTopicKey = "all",
  expandedHistorySlugs,
  fullProjectStates,
  loadingProjectSlugs,
  collapsedTopicKeys,
  searchQuery = "",
  statusFilter = "all",
  kindFilter = "all",
  nodeLookup: externalNodeLookup,
  lastSyncMap,
  onlyLastSync = false,
  lastSyncNodeIds,
}: ProjectRecentTopicStreamInput): MemoryStreamRow[] {
  const baseLookup = externalNodeLookup ?? buildNodeLookupMap(projects);
  const rows: MemoryStreamRow[] = [];

  for (const project of projects) {
    const expandedHistory =
      expandedHistorySlugs?.has(project.projectKey) ?? false;
    const loadingHistory =
      loadingProjectSlugs?.has(project.projectKey) ?? false;
    const fullState = fullProjectStates?.[project.projectKey];

    const effectiveProject = resolveExpandedRecentProject(project, {
      expandedHistory,
      fullState,
      kindFilter,
      searchQuery,
      statusFilter,
      onlyLastSync,
      lastSyncNodeIds,
    });

    const allTopics = effectiveProject.topics ?? [];
    let effectiveTopics = allTopics;
    if (selectedTopicKey !== "all") {
      if (selectedTopicKey.startsWith("project:")) {
        const targetProjectKey = selectedTopicKey.slice("project:".length);
        effectiveTopics =
          project.projectKey === targetProjectKey ? allTopics : [];
      } else {
        effectiveTopics = allTopics.filter(
          (topic) =>
            `${project.projectKey}::${topic.topicId}` === selectedTopicKey,
        );
      }
    }

    if (effectiveTopics.length === 0) {
      continue;
    }

    let mergedLookup = baseLookup;
    if (expandedHistory && fullState) {
      const nextLookup = new Map(baseLookup);
      for (const topic of effectiveProject.topics ?? []) {
        for (const node of topic.nodes) {
          nextLookup.set(node.id, node);
        }
      }
      mergedLookup = nextLookup;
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

    rows.push({
      kind: "project-header",
      key: `project:${project.projectKey}`,
      project: effectiveProject,
      topicCount: effectiveTopics.length,
      totalNodes,
      unexploredCount,
      watermarkCount,
      expandedHistory,
      loadingHistory,
    });

    if (expandedHistory) {
      rows.push({
        kind: "project-history-banner",
        key: `project-banner:${project.projectKey}`,
        projectKey: project.projectKey,
        loadingHistory,
        watermarkCount: fullState?.watermarkCount ?? null,
        hasFullState: Boolean(fullState),
      });
    }

    for (const topic of effectiveTopics) {
      const topicKey: `${string}::${string}` = `${project.projectKey}::${topic.topicId}`;
      const collapsed = collapsedTopicKeys?.has(topicKey) ?? false;
      const topicUnexplored = topic.nodes.filter(
        (node) => node.status === "unexplored",
      ).length;

      rows.push({
        kind: "topic-header",
        key: `topic:${project.projectKey}::${topic.topicId}`,
        topicKey,
        projectKey: project.projectKey,
        topic,
        collapsed,
        unexploredCount: topicUnexplored,
      });

      if (!collapsed) {
        const branches = flattenTreeHierarchy(buildTreeHierarchy(topic.nodes));
        for (const branch of branches) {
          rows.push({
            kind: "project-node",
            key: `node:${project.projectKey}::${topic.topicId}::${branch.id}`,
            projectKey: project.projectKey,
            projectTitle: effectiveProject.projectTitle,
            projectPath: effectiveProject.projectPath,
            topicName: topic.topic,
            node: branch,
            depth: branch.depth,
            lastSyncAction: lastSyncMap?.get(branch.id) ?? null,
            nodeLookup: mergedLookup,
          });
        }
      }
    }
  }

  return rows;
}

export interface ProjectDateRailStreamInput {
  projects: RecentProjectView[];
  selectedDateKey?: string;
  nodeLookup?: Map<string, RecentTreeNodeView>;
  lastSyncMap?: Map<string, LastSyncNodeAction>;
  t: Translator;
}

export function projectDateRailStreamRows({
  projects,
  selectedDateKey = "all",
  nodeLookup: externalNodeLookup,
  lastSyncMap,
  t,
}: ProjectDateRailStreamInput): MemoryStreamRow[] {
  const grouped = groupProjectsByDateRail(projects, t);
  const days =
    selectedDateKey === "all"
      ? grouped
      : grouped.filter((day) => day.dateKey === selectedDateKey);
  const baseLookup = externalNodeLookup ?? buildNodeLookupMap(projects);
  const rows: MemoryStreamRow[] = [];

  for (const day of days) {
    rows.push({
      kind: "date-header",
      key: `date:${day.dateKey}`,
      dateKey: day.dateKey,
      dateTitle: day.dateTitle,
      relativeLabel: day.relativeLabel || undefined,
      totalNodes: day.totalNodes,
    });

    for (const projectGroup of day.projects) {
      rows.push({
        kind: "date-project-header",
        key: `date-project:${day.dateKey}::${projectGroup.projectKey}`,
        dateKey: day.dateKey,
        projectKey: projectGroup.projectKey,
        projectTitle: projectGroup.projectTitle,
        entryCount: projectGroup.entries.length,
      });

      for (const entry of projectGroup.entries) {
        rows.push({
          kind: "date-node",
          key: `date-node:${day.dateKey}::${projectGroup.projectKey}::${entry.node.id}`,
          projectKey: projectGroup.projectKey,
          projectTitle: projectGroup.projectTitle,
          projectPath: projectGroup.projectPath,
          topicName: entry.topicName,
          node: entry.node,
          lastSyncAction: lastSyncMap?.get(entry.node.id) ?? null,
          nodeLookup: baseLookup,
        });
      }
    }
  }

  return rows;
}
