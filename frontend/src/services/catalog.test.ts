import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  fallbackNavigationModel,
  fallbackProfiles,
  fallbackSkillGroups,
} from "../mock/catalog";
import {
  backupSkills,
  createSource,
  getNavigationModel,
  getOverview,
  listAppShortcutSettings,
  listAssetMountStatuses,
  listAssets,
  listProfiles,
  listSkillGroups,
  listSkillSources,
  listSourceAssets,
  listSources,
  scanSources,
  setSkillGroupManualMembers,
  startSkillBackupTask,
} from "./catalog";

const invokeMock = vi.hoisted(() => vi.fn());
const openMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: openMock,
}));

describe("catalog services", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    openMock.mockReset();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("backs up each unique Skill asset id", async () => {
    invokeMock.mockImplementation(
      async (_command: string, args: { assetId: string }) => ({
        id: args.assetId,
        source_id: "source-a",
        name: args.assetId,
        kind: "skill",
        format: "directory",
        relative_path: args.assetId,
        stored_path: `/tmp/${args.assetId}`,
        entry_file: null,
        description: null,
        content_hash: null,
        discovered_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
      }),
    );

    const results = await backupSkills(["skill-a", "skill-a", "skill-b"]);

    expect(results.map((asset) => asset.id)).toEqual(["skill-a", "skill-b"]);
    expect(invokeMock).toHaveBeenNthCalledWith(1, "backup_skill", {
      assetId: "skill-a",
    });
    expect(invokeMock).toHaveBeenNthCalledWith(2, "backup_skill", {
      assetId: "skill-b",
    });
    expect(invokeMock).toHaveBeenCalledTimes(2);
  });

  it("starts one background task for unique Skill asset ids", async () => {
    const runningTask = {
      id: "skill-backup-1",
      status: "running",
      asset_ids: ["skill-a", "skill-b"],
      total_count: 2,
      completed_count: 0,
      failed_count: 0,
      current_asset_id: "skill-a",
      started_at: "2026-06-18T00:00:00Z",
      finished_at: null,
      assets: [],
      errors: [],
      error: null,
    } as const;
    invokeMock.mockResolvedValue(runningTask);

    const result = await startSkillBackupTask([
      " skill-a ",
      "skill-a",
      "skill-b",
      "",
    ]);

    expect(result).toEqual(runningTask);
    expect(invokeMock).toHaveBeenCalledWith("backup_skills", {
      assetIds: ["skill-a", "skill-b"],
    });
    expect(invokeMock).toHaveBeenCalledTimes(1);
  });

  it("adds new default Memory navigation to an older browser-preview model without overwriting custom labels", async () => {
    const storedModel = JSON.parse(JSON.stringify(fallbackNavigationModel));
    storedModel.headerTabs = storedModel.headerTabs
      .filter((tab: { id: string }) => tab.id !== "memory")
      .map((tab: { id: string; label: string }) =>
        tab.id === "skills" ? { ...tab, label: "My Skills" } : tab,
      );
    delete storedModel.subNavItems.memory;
    const storage = createMockLocalStorage();
    storage.setItem(
      "assetiweave.preview.navigation",
      JSON.stringify(storedModel),
    );
    vi.stubGlobal("localStorage", storage);
    invokeMock.mockRejectedValueOnce(new Error("browser preview"));

    const model = await getNavigationModel();

    expect(model.headerTabs.find((tab) => tab.id === "skills")?.label).toBe(
      "My Skills",
    );
    expect(model.headerTabs.some((tab) => tab.id === "memory")).toBe(true);
    expect(model.subNavItems.memory.map((item) => item.routeKey)).toEqual([
      "memory.recent",
      "memory.recall",
    ]);
  });

  it("does not expose a synchronous desktop scan fallback", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });

    await expect(scanSources()).rejects.toThrow(
      "Desktop source scans must use startSourceScan",
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  describe("desktop error handling and preview fallback", () => {
    it("rejects listAssets in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listAssets("skill")).rejects.toThrow("tauri error");
    });

    it("falls back to mock data for listAssets in browser preview environment", async () => {
      vi.stubGlobal("window", {});
      invokeMock.mockRejectedValueOnce(new Error("no tauri"));

      const assets = await listAssets("skill");
      expect(assets.length).toBeGreaterThan(0);
      expect(assets.every((a) => a.kind === "skill")).toBe(true);
    });

    it("rejects getOverview in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(getOverview()).rejects.toThrow("tauri error");
    });

    it("rejects listSources in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listSources()).rejects.toThrow("tauri error");
    });

    it("rejects listProfiles in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listProfiles()).rejects.toThrow("tauri error");
    });

    it("rejects listAppShortcutSettings in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listAppShortcutSettings()).rejects.toThrow("tauri error");
    });

    it("rejects listAssetMountStatuses in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listAssetMountStatuses()).rejects.toThrow("tauri error");
    });

    it("rejects getNavigationModel in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(getNavigationModel()).rejects.toThrow("tauri error");
    });

    it("rejects listSourceAssets in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listSourceAssets("skill")).rejects.toThrow("tauri error");
    });

    it("rejects listSkillSources in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listSkillSources()).rejects.toThrow("tauri error");
    });

    it("rejects createSource in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(
        createSource({
          name: "Test",
          kind: "local",
          scanner_kind: "skill",
          root_path: "/test",
          include_globs: [],
          exclude_globs: [],
          enabled: true,
          priority: 0,
        }),
      ).rejects.toThrow("tauri error");
    });

    it("rejects listSkillGroups in desktop environment when invoke fails", async () => {
      vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
      invokeMock.mockRejectedValueOnce(new Error("tauri error"));

      await expect(listSkillGroups()).rejects.toThrow("tauri error");
    });

    it("falls back to defaults when browser-preview localStorage holds malformed JSON or wrong shapes", async () => {
      vi.stubGlobal("window", {});
      const storage = createMockLocalStorage();
      storage.setItem("assetiweave.preview.navigation", "{not-json");
      storage.setItem("assetiweave.preview.profiles", JSON.stringify({}));
      storage.setItem(
        "assetiweave.preview.appShortcuts",
        JSON.stringify([{ wrong: true }]),
      );
      storage.setItem(
        "assetiweave.preview.skillGroups",
        JSON.stringify([{ group: null }]),
      );
      vi.stubGlobal("localStorage", storage);
      invokeMock.mockRejectedValue(new Error("browser preview"));

      const model = await getNavigationModel();
      expect(model.railItems.length).toBe(
        fallbackNavigationModel.railItems.length,
      );

      const profiles = await listProfiles();
      expect(profiles).toEqual(fallbackProfiles);

      const shortcuts = await listAppShortcutSettings();
      expect(shortcuts.map((item) => item.profileId)).toEqual(
        fallbackProfiles.map((item) => item.id),
      );

      const groups = await listSkillGroups();
      expect(groups.map((item) => item.group.id)).toEqual(
        fallbackSkillGroups.map((item) => item.group.id),
      );
    });

    it("auto-mounts newly added manual group members in browser preview when all previous members are mounted", async () => {
      vi.stubGlobal("window", {});
      const storage = createMockLocalStorage();
      const targetGroup = structuredClone(fallbackSkillGroups[0]!);
      const allSkillIds = [
        ...new Set([
          ...targetGroup.members.map((item) => item.asset_id),
          ...fallbackSkillGroups.flatMap((group) =>
            group.members.map((item) => item.asset_id),
          ),
        ]),
      ];
      const existingMemberId = targetGroup.members[0]!.asset_id;
      const newMemberId = allSkillIds.find((id) => id !== existingMemberId)!;
      const mountedProfileId = fallbackProfiles[0]!.id;
      const unmountedProfileId = fallbackProfiles[1]!.id;
      const seededGroup = {
        ...targetGroup,
        group: {
          ...targetGroup.group,
          enabled: true,
          rules: {
            source_ids: [],
            relative_path_globs: [],
            name_contains: null,
          },
        },
        members: [{ asset_id: existingMemberId, origin: "manual" as const }],
        manual_asset_ids: [existingMemberId],
      };
      storage.setItem(
        "assetiweave.preview.skillGroups",
        JSON.stringify([seededGroup]),
      );
      storage.setItem(
        "assetiweave.preview.mountStatuses",
        JSON.stringify([
          {
            asset_id: existingMemberId,
            profile_id: mountedProfileId,
            target_dir: fallbackProfiles[0]!.target_paths[0] ?? "",
            target_path: `${fallbackProfiles[0]!.target_paths[0] ?? ""}/${existingMemberId}`,
            state: "mounted",
            linked_source: "/mock/source",
          },
        ]),
      );
      vi.stubGlobal("localStorage", storage);
      invokeMock.mockRejectedValue(new Error("browser preview"));

      await setSkillGroupManualMembers(seededGroup.group.id, [
        existingMemberId,
        newMemberId,
      ]);

      const statuses = await listAssetMountStatuses();
      expect(
        statuses.find(
          (status) =>
            status.asset_id === newMemberId &&
            status.profile_id === mountedProfileId,
        )?.state,
      ).toBe("mounted");
      expect(
        statuses.find(
          (status) =>
            status.asset_id === newMemberId &&
            status.profile_id === unmountedProfileId,
        )?.state,
      ).toBe("not_mounted");
    });
  });
});

function createMockLocalStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: vi.fn(() => values.clear()),
    getItem: vi.fn((key: string) => values.get(key) ?? null),
    key: vi.fn((index: number) => Array.from(values.keys())[index] ?? null),
    removeItem: vi.fn((key: string) => values.delete(key)),
    setItem: vi.fn((key: string, value: string) => values.set(key, value)),
  };
}
