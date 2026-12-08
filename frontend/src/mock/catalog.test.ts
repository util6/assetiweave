import { describe, expect, it } from "vitest";
import { fallbackProfiles } from "./catalog";

function profileTargetPaths(id: string): string[] {
  const profile = fallbackProfiles.find((item) => item.id === id);
  expect(profile, `missing fallback profile: ${id}`).toBeDefined();
  return profile!.target_paths;
}

describe("fallbackProfiles default target paths", () => {
  it("points the opencode default profile at the portable XDG config home anchor", () => {
    expect(profileTargetPaths("opencode")).toEqual([
      "~/.config/opencode/skills",
    ]);
  });

  it("points the cursor default profile at the portable home anchor", () => {
    expect(profileTargetPaths("cursor")).toEqual(["~/.cursor/skills"]);
  });
});
