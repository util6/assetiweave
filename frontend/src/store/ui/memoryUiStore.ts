import { create, type StoreApi, type UseBoundStore } from "zustand";
import type {
  MemoryTimeRangeSelection,
  RecentKindFilter,
  RecentStatusFilter,
  RecentViewMode,
} from "../../components/memory/recent/recentModel";

/**
 * 记忆工作区的持久 UI 状态：Recent 的视图/筛选/展开态与 Recall 的活跃会话。
 * Recall 的会话 ID 必须跨路由保留，否则用户切去对话记录核对证据再回来就会丢失回溯上下文。
 */
export interface MemoryUiState {
  // Recent
  view: RecentViewMode;
  statusFilter: RecentStatusFilter;
  kindFilter: RecentKindFilter;
  selectedProjectKey: string;
  selectedTopicKey: string;
  selectedDateKey: string;
  searchQuery: string;
  timeRange: MemoryTimeRangeSelection;
  onlyLastSync: boolean;
  expandedHistorySlugs: string[];
  collapsedTopicKeys: string[];
  expandedDetailNodeIds: string[];
  recentScrollTop: number;
  // Recall
  recallSessionId: string | null;
  recallProjectPath: string;
  recallDraft: string;
  recallScrollTop: number;

  setView(view: RecentViewMode): void;
  setStatusFilter(statusFilter: RecentStatusFilter): void;
  setKindFilter(kindFilter: RecentKindFilter): void;
  setSelectedProjectKey(projectKey: string): void;
  setSelectedTopicKey(topicKey: string): void;
  setSelectedDateKey(dateKey: string): void;
  setSearchQuery(searchQuery: string): void;
  setTimeRange(timeRange: MemoryTimeRangeSelection): void;
  setOnlyLastSync(onlyLastSync: boolean): void;
  toggleExpandedHistory(projectSlug: string): void;
  clearExpandedHistory(): void;
  toggleCollapsedTopicKey(topicKey: string): void;
  toggleExpandedDetailNodeId(nodeId: string): void;
  setRecentScrollTop(top: number): void;
  setRecallSessionId(sessionId: string | null): void;
  setRecallProjectPath(projectPath: string): void;
  setRecallDraft(draft: string): void;
  setRecallScrollTop(top: number): void;
  reset(): void;
}

function createInitialMemoryUiState() {
  return {
    collapsedTopicKeys: [] as string[],
    expandedDetailNodeIds: [] as string[],
    expandedHistorySlugs: [] as string[],
    onlyLastSync: false,
    recallDraft: "",
    recallProjectPath: "",
    recallScrollTop: 0,
    recallSessionId: null,
    recentScrollTop: 0,
    searchQuery: "",
    selectedDateKey: "all",
    selectedProjectKey: "all",
    selectedTopicKey: "all",
    kindFilter: "all" as RecentKindFilter,
    statusFilter: "all" as RecentStatusFilter,
    timeRange: {
      preset: "48h",
      startDate: null,
      endDate: null,
    } as MemoryTimeRangeSelection,
    view: "project" as RecentViewMode,
  };
}

export const useMemoryUiStore: UseBoundStore<StoreApi<MemoryUiState>> =
  create<MemoryUiState>()((set) => ({
    ...createInitialMemoryUiState(),
    setView: (view) => set({ view }),
    setStatusFilter: (statusFilter) => set({ statusFilter }),
    setKindFilter: (kindFilter) => set({ kindFilter }),
    setSelectedProjectKey: (selectedProjectKey) => set({ selectedProjectKey }),
    setSelectedTopicKey: (selectedTopicKey) => set({ selectedTopicKey }),
    setSelectedDateKey: (selectedDateKey) => set({ selectedDateKey }),
    setSearchQuery: (searchQuery) => set({ searchQuery }),
    setTimeRange: (timeRange) => set({ timeRange }),
    setOnlyLastSync: (onlyLastSync) => set({ onlyLastSync }),
    toggleExpandedHistory: (projectSlug) =>
      set((state) => ({
        expandedHistorySlugs: state.expandedHistorySlugs.includes(projectSlug)
          ? state.expandedHistorySlugs.filter((slug) => slug !== projectSlug)
          : [...state.expandedHistorySlugs, projectSlug],
      })),
    clearExpandedHistory: () => set({ expandedHistorySlugs: [] }),
    toggleCollapsedTopicKey: (topicKey) =>
      set((state) => ({
        collapsedTopicKeys: state.collapsedTopicKeys.includes(topicKey)
          ? state.collapsedTopicKeys.filter((key) => key !== topicKey)
          : [...state.collapsedTopicKeys, topicKey],
      })),
    toggleExpandedDetailNodeId: (nodeId) =>
      set((state) => ({
        expandedDetailNodeIds: state.expandedDetailNodeIds.includes(nodeId)
          ? state.expandedDetailNodeIds.filter((id) => id !== nodeId)
          : [...state.expandedDetailNodeIds, nodeId],
      })),
    setRecentScrollTop: (recentScrollTop) => set({ recentScrollTop }),
    setRecallSessionId: (recallSessionId) => set({ recallSessionId }),
    setRecallProjectPath: (recallProjectPath) => set({ recallProjectPath }),
    setRecallDraft: (recallDraft) => set({ recallDraft }),
    setRecallScrollTop: (recallScrollTop) =>
      set((state) =>
        state.recallScrollTop === recallScrollTop ? state : { recallScrollTop },
      ),
    reset: () => set(createInitialMemoryUiState()),
  }));
