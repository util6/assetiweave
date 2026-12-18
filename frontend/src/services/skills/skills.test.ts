import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  diagnoseSkillHealth,
  migrateTargetToManifest,
  reconcileTarget,
  rehydrateSkills,
} from "./index";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
}));

describe("skills subdomain services", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("invokes rehydrate_skills with expected params payload", async () => {
    const response = {
      dryRun: false,
      mode: "branch" as const,
      sources: [
        {
          sourceId: "src-1",
          sourceName: "agents",
          rootPath: "~/.agents/skills",
          repoRoot: "~/.agents",
          remoteUrl: "https://github.com/util6/agents.git",
          action: "cloned",
          checkedOutSha: "abc1234",
          error: null,
        },
      ],
      upstreams: [],
      rescannedSkillCount: 4,
      reconcileResults: [],
    };
    invokeMock.mockResolvedValue(response);

    const result = await rehydrateSkills({
      sourceId: "src-1",
      mode: "branch",
      dryRun: false,
      reconcile: true,
    });

    expect(result).toEqual(response);
    expect(invokeMock).toHaveBeenCalledWith("rehydrate_skills", {
      params: {
        sourceId: "src-1",
        mode: "branch",
        dryRun: false,
        reconcile: true,
      },
    });
  });

  it("invokes reconcile_target and migrate_target_to_manifest", async () => {
    invokeMock
      .mockResolvedValueOnce([
        {
          target_id: "antigravity",
          strategy: "manifest_reference",
          dry_run: false,
          manifest_path: "~/.gemini/config/skills.json",
          projection_path: "~/.assetiweave/projections/antigravity.skills.json",
          applied_count: 2,
          removed_count: 0,
          skipped_conflicts: [],
          changed: true,
        },
      ])
      .mockResolvedValueOnce({
        target_id: "antigravity",
        dry_run: false,
        manifest_path: "~/.gemini/config/skills.json",
        projection_path: "~/.assetiweave/projections/antigravity.skills.json",
        migrated_skills: ["skill-a"],
        removed_symlinks: ["~/.antigravity/skills/skill-a"],
        skipped_entries: [],
        verified: true,
      });

    const reconciled = await reconcileTarget("antigravity", false);
    const migrated = await migrateTargetToManifest("antigravity", false);

    expect(reconciled).toHaveLength(1);
    expect(reconciled[0]?.changed).toBe(true);
    expect(migrated.verified).toBe(true);
    expect(invokeMock).toHaveBeenNthCalledWith(1, "reconcile_target", {
      targetId: "antigravity",
      dryRun: false,
    });
    expect(invokeMock).toHaveBeenNthCalledWith(
      2,
      "migrate_target_to_manifest",
      {
        targetId: "antigravity",
        dryRun: false,
      },
    );
  });

  it("invokes diagnose_skill_health and falls back safely in browser preview", async () => {
    const report = {
      healthy: true,
      issueCount: 0,
      errorCount: 0,
      warningCount: 0,
      checkedTargets: 7,
      checkedSources: 3,
      checkedSkills: 12,
      issues: [],
    };
    invokeMock.mockResolvedValueOnce(report);

    expect(await diagnoseSkillHealth()).toEqual(report);
    expect(invokeMock).toHaveBeenCalledWith("diagnose_skill_health");

    vi.stubGlobal("window", {});
    invokeMock.mockRejectedValueOnce(new Error("preview"));
    const previewReport = await diagnoseSkillHealth();
    expect(previewReport.healthy).toBe(true);
    expect(previewReport.issues).toEqual([]);
  });
});
