import { describe, expect, it } from "vitest";
import type { Asset } from "../types";
import { resolveAssetInvocationDisplay } from "./skillInvocationStats";

const canonical: Asset = {
  id: "sk-canonical",
  source_id: "src-a",
  name: "tdd",
  kind: "skill",
  format: "directory",
  relative_path: "skills/tdd/SKILL.md",
  stored_path: "/repo-a/skills/tdd/SKILL.md",
  discovered_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
  hidden_asset_ids: ["sk-hidden"],
};

describe("resolveAssetInvocationDisplay", () => {
  it("rolls up hidden duplicate invocation counts and targets the invoked copy", () => {
    const resolved = resolveAssetInvocationDisplay(canonical, {
      "sk-canonical": {
        skill_id: "sk-canonical",
        turn_count: 0,
        session_count: 0,
        ambiguous_turn_count: 0,
      },
      "sk-hidden": {
        skill_id: "sk-hidden",
        turn_count: 5,
        session_count: 3,
        ambiguous_turn_count: 1,
        last_invoked_at: "2026-12-26T00:00:00Z",
      },
    });

    expect(resolved.tracked).toBe(true);
    expect(resolved.targetSkillId).toBe("sk-hidden");
    expect(resolved.stats).toEqual({
      skill_id: "sk-canonical",
      turn_count: 5,
      session_count: 3,
      ambiguous_turn_count: 1,
      last_invoked_at: "2026-12-26T00:00:00Z",
    });
  });

  it("uses max ambiguous turn count across duplicates and prefers canonical on ties", () => {
    const resolved = resolveAssetInvocationDisplay(canonical, {
      "sk-canonical": {
        skill_id: "sk-canonical",
        turn_count: 0,
        session_count: 0,
        ambiguous_turn_count: 2,
      },
      "sk-hidden": {
        skill_id: "sk-hidden",
        turn_count: 0,
        session_count: 0,
        ambiguous_turn_count: 2,
      },
    });

    expect(resolved.targetSkillId).toBe("sk-canonical");
    expect(resolved.stats?.ambiguous_turn_count).toBe(2);
  });

  it("marks assets absent from bySkillId as untracked", () => {
    const resolved = resolveAssetInvocationDisplay(canonical, {});
    expect(resolved).toEqual({
      tracked: false,
      targetSkillId: "sk-canonical",
      stats: undefined,
    });
  });
});
