import { afterEach, describe, expect, it } from "vitest";
import { useMemoryUiStore } from "./memoryUiStore";

afterEach(() => useMemoryUiStore.getState().reset());

describe("memoryUiStore", () => {
  it("keeps the active recall conversation, project path and draft across route switches", () => {
    const store = useMemoryUiStore.getState();
    store.setRecallSessionId("recall-1");
    store.setRecallProjectPath("/Users/demo/assetiweave");
    store.setRecallDraft("上次没发出去的追问");

    const restored = useMemoryUiStore.getState();
    expect(restored.recallSessionId).toBe("recall-1");
    expect(restored.recallProjectPath).toBe("/Users/demo/assetiweave");
    expect(restored.recallDraft).toBe("上次没发出去的追问");
  });

  it("toggles expanded project history without losing other slugs", () => {
    const store = useMemoryUiStore.getState();
    store.toggleExpandedHistory("assetiweave");
    store.toggleExpandedHistory("memory-rewrite");

    expect(useMemoryUiStore.getState().expandedHistorySlugs).toEqual([
      "assetiweave",
      "memory-rewrite",
    ]);

    useMemoryUiStore.getState().toggleExpandedHistory("assetiweave");
    expect(useMemoryUiStore.getState().expandedHistorySlugs).toEqual([
      "memory-rewrite",
    ]);
  });

  it("toggles collapsed topic keys and clears them on reset", () => {
    const store = useMemoryUiStore.getState();
    store.toggleCollapsedTopicKey("assetiweave::topic-1");
    store.toggleCollapsedTopicKey("assetiweave::topic-2");

    expect(useMemoryUiStore.getState().collapsedTopicKeys).toEqual([
      "assetiweave::topic-1",
      "assetiweave::topic-2",
    ]);

    useMemoryUiStore.getState().toggleCollapsedTopicKey("assetiweave::topic-1");
    expect(useMemoryUiStore.getState().collapsedTopicKeys).toEqual([
      "assetiweave::topic-2",
    ]);

    useMemoryUiStore.getState().reset();
    expect(useMemoryUiStore.getState().collapsedTopicKeys).toEqual([]);
  });

  it("keeps recent filters and scroll position and resets them on demand", () => {
    const store = useMemoryUiStore.getState();
    store.setView("time");
    store.setStatusFilter("unexplored");
    store.setSelectedProjectKey("assetiweave");
    store.setSelectedTopicKey("assetiweave::topic-1");
    store.setSelectedDateKey("2026-11-13");
    store.setSearchQuery("date rail");
    store.setTimeRange({ preset: "7d", startDate: null, endDate: null });
    store.setOnlyLastSync(true);
    store.setRecentScrollTop(480);

    const restored = useMemoryUiStore.getState();
    expect(restored.view).toBe("time");
    expect(restored.statusFilter).toBe("unexplored");
    expect(restored.selectedProjectKey).toBe("assetiweave");
    expect(restored.selectedTopicKey).toBe("assetiweave::topic-1");
    expect(restored.selectedDateKey).toBe("2026-11-13");
    expect(restored.searchQuery).toBe("date rail");
    expect(restored.timeRange.preset).toBe("7d");
    expect(restored.onlyLastSync).toBe(true);
    expect(restored.recentScrollTop).toBe(480);

    useMemoryUiStore.getState().reset();
    const reset = useMemoryUiStore.getState();
    expect(reset.view).toBe("project");
    expect(reset.statusFilter).toBe("all");
    expect(reset.selectedProjectKey).toBe("all");
    expect(reset.searchQuery).toBe("");
    expect(reset.timeRange.preset).toBe("48h");
    expect(reset.onlyLastSync).toBe(false);
    expect(reset.recentScrollTop).toBe(0);
    expect(reset.recallSessionId).toBeNull();
    expect(reset.expandedHistorySlugs).toEqual([]);
  });
});
