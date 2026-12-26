import { afterEach, describe, expect, it } from "vitest";
import { useSkillsUiStore } from "./skillsUiStore";

afterEach(() => {
  useSkillsUiStore.getState().reset();
});

describe("skillsUiStore", () => {
  it("preserves catalog, sources, groups, and mounts UI slices independently and resets cleanly", () => {
    const store = useSkillsUiStore.getState();

    store.updateCatalog((slice) => ({
      ...slice,
      viewMode: "grid",
      kindFilters: ["skill"],
      sourceFilters: ["src-1"],
      sortBy: "invocations",
      sortDirection: "asc",
    }));
    store.setCatalogScrollTop(210);

    store.updateSources((slice) => ({
      ...slice,
      query: "demo",
      viewMode: "columns",
      selectedSourceId: "src-1",
      expandedSourceIds: ["src-1"],
    }));
    store.setSourcesScrollTop(90);

    store.updateGroups((slice) => ({
      ...slice,
      query: "core",
      viewMode: "columns",
      selectedGroupId: "grp-1",
      expandedGroupIds: ["grp-1"],
      selectedGroupIds: ["grp-1"],
      groupMountMode: "additive",
    }));
    store.setGroupsScrollTop(140);

    store.updateMounts((slice) => ({
      ...slice,
      query: "claude",
      viewMode: "columns",
      selectedProfileId: "claude",
      selectedScopeId: "source:src-1",
      expandedProfileIds: ["claude"],
    }));
    store.setMountsScrollTop(300);

    const next = useSkillsUiStore.getState();
    expect(next.catalog).toEqual({
      viewMode: "grid",
      kindFilters: ["skill"],
      sourceFilters: ["src-1"],
      sortBy: "invocations",
      sortDirection: "asc",
      scrollTop: 210,
    });
    expect(next.sources.selectedSourceId).toBe("src-1");
    expect(next.sources.scrollTop).toBe(90);
    expect(next.groups.groupMountMode).toBe("additive");
    expect(next.groups.scrollTop).toBe(140);
    expect(next.mounts.selectedProfileId).toBe("claude");
    expect(next.mounts.scrollTop).toBe(300);

    next.reset();
    const after = useSkillsUiStore.getState();
    expect(after.catalog.viewMode).toBe("list");
    expect(after.catalog.scrollTop).toBe(0);
    expect(after.sources.query).toBe("");
    expect(after.groups.expandedGroupIds).toEqual([]);
    expect(after.mounts.viewMode).toBe("list");
  });
});
