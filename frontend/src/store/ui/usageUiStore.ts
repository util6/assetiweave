import { create, type StoreApi, type UseBoundStore } from "zustand";

export type UsageTimeRangeValue =
  | "last_30_days"
  | "today"
  | "last_7_days"
  | "last_90_days"
  | "all_time"
  | "custom";

export interface UsageUiState {
  timeRange: UsageTimeRangeValue;
  startDate: string | null;
  endDate: string | null;
  selectedInstance: string;
  selectedProject: string;

  setTimeRange(timeRange: UsageTimeRangeValue): void;
  setDateRange(startDate: string | null, endDate: string | null): void;
  setSelectedInstance(instance: string): void;
  setSelectedProject(project: string): void;
  reset(): void;
}

function createInitialUsageUiState() {
  return {
    endDate: null,
    selectedInstance: "all",
    selectedProject: "all",
    startDate: null,
    timeRange: "last_7_days" as UsageTimeRangeValue,
  };
}

export const useUsageUiStore: UseBoundStore<StoreApi<UsageUiState>> =
  create<UsageUiState>()((set) => ({
    ...createInitialUsageUiState(),
    setTimeRange: (timeRange) => set({ timeRange }),
    setDateRange: (startDate, endDate) => set({ startDate, endDate }),
    setSelectedInstance: (selectedInstance) => set({ selectedInstance }),
    setSelectedProject: (selectedProject) => set({ selectedProject }),
    reset: () => set(createInitialUsageUiState()),
  }));
