import { afterEach, describe, expect, it } from "vitest";
import { useUsageUiStore } from "./usageUiStore";

afterEach(() => useUsageUiStore.getState().reset());

describe("usageUiStore", () => {
  it("defaults to the last 7 days across all instances and projects", () => {
    const state = useUsageUiStore.getState();
    expect(state.timeRange).toBe("last_7_days");
    expect(state.startDate).toBeNull();
    expect(state.endDate).toBeNull();
    expect(state.selectedInstance).toBe("all");
    expect(state.selectedProject).toBe("all");
  });

  it("preserves time range, instance and project filters across route switches", () => {
    const store = useUsageUiStore.getState();
    store.setTimeRange("custom");
    store.setDateRange("2026-11-01", "2026-11-20");
    store.setSelectedInstance("src-1");
    store.setSelectedProject("proj-1");

    const restored = useUsageUiStore.getState();
    expect(restored.timeRange).toBe("custom");
    expect(restored.startDate).toBe("2026-11-01");
    expect(restored.endDate).toBe("2026-11-20");
    expect(restored.selectedInstance).toBe("src-1");
    expect(restored.selectedProject).toBe("proj-1");
  });

  it("resets every filter back to the defaults", () => {
    const store = useUsageUiStore.getState();
    store.setTimeRange("last_90_days");
    store.setSelectedInstance("src-1");
    store.reset();

    const state = useUsageUiStore.getState();
    expect(state.timeRange).toBe("last_7_days");
    expect(state.selectedInstance).toBe("all");
    expect(state.selectedProject).toBe("all");
  });
});
