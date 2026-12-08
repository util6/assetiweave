import { describe, expect, it } from "vitest";
import type { TargetProfile } from "../types";
import { isDefaultAppProfileId } from "./defaultApps";
import {
  buildTargetProfileInput,
  defaultAppShortcut,
  deriveProfileId,
  displayProfilePath,
  hasProfileIdConflict,
  targetProfileFromInput,
} from "./profile";

describe("profile helpers", () => {
  it("derives stable profile ids from app names", () => {
    expect(deriveProfileId("Team App")).toBe("team-app");
    expect(deriveProfileId("  Codex++ Skills  ")).toBe("codex-skills");
  });

  it("detects duplicate profile ids except for the edited profile", () => {
    const profiles = [profile("codex"), profile("team-app")];

    expect(hasProfileIdConflict("team-app", profiles)).toBe(true);
    expect(hasProfileIdConflict("team-app", profiles, "team-app")).toBe(false);
  });

  it("builds skill-only target profile input from app form values", () => {
    expect(
      targetProfileFromInput(
        buildTargetProfileInput({
          accentColor: "#8c909f",
          appKind: "custom",
          displayIcon: "T",
          enabled: true,
          name: " Team App ",
          shortcutEnabled: true,
          targetPath: " ~/team-app/skills ",
        }),
      ),
    ).toMatchObject({
      app_kind: "custom",
      id: "team-app",
      include: { kinds: ["skill"] },
      name: "Team App",
      supported_kinds: ["skill"],
      target_paths: ["~/team-app/skills"],
    });
  });

  it("prefers the backend display path over the stored portable anchor", () => {
    expect(
      displayProfilePath({
        ...profile("custom"),
        display_target_paths: [
          "~/Library/Application Support/CustomApp/skills",
        ],
        target_paths: ["@config/CustomApp/skills"],
      }),
    ).toBe("~/Library/Application Support/CustomApp/skills");
  });

  it("falls back to home abbreviation when display_target_paths is absent", () => {
    expect(displayProfilePath(profile("team-app"))).toBe("~/team-app/skills");
    expect(
      displayProfilePath({
        ...profile("team-app"),
        display_target_paths: [],
        target_paths: ["/Users/alice/team-app/skills"],
      }),
    ).toBe("~/team-app/skills");
    expect(
      displayProfilePath({
        ...profile("team-app"),
        display_target_paths: undefined,
      }),
    ).not.toContain("undefined");
  });

  it("keeps the original portable anchor when the path input is untouched", () => {
    const editingProfile = {
      ...profile("custom"),
      display_target_paths: ["~/Library/Application Support/CustomApp/skills"],
      name: "CustomApp",
      target_paths: ["@config/CustomApp/skills"],
    };

    const input = buildTargetProfileInput(
      {
        accentColor: "#8c909f",
        appKind: "custom",
        displayIcon: "C",
        enabled: true,
        name: "Renamed CustomApp",
        shortcutEnabled: true,
        targetPath: "~/Library/Application Support/CustomApp/skills",
      },
      editingProfile,
    );

    expect(input.name).toBe("Renamed CustomApp");
    expect(input.target_paths).toEqual(["@config/CustomApp/skills"]);
  });

  it("submits the new path when the user actually changes it", () => {
    const editingProfile = {
      ...profile("custom"),
      display_target_paths: ["~/Library/Application Support/CustomApp/skills"],
      target_paths: ["@config/CustomApp/skills"],
    };

    expect(
      buildTargetProfileInput(
        {
          accentColor: "#8c909f",
          appKind: "custom",
          displayIcon: "C",
          enabled: true,
          name: "CustomApp",
          shortcutEnabled: true,
          targetPath: "~/.config/custom-app/skills",
        },
        editingProfile,
      ).target_paths,
    ).toEqual(["~/.config/custom-app/skills"]);
  });

  it("preserves secondary target_paths entries when editing or keeping the primary path", () => {
    const multiPathProfile = {
      ...profile("custom-multi"),
      display_target_paths: [
        "~/Library/Application Support/CustomApp/skills",
        "~/extra/skills",
      ],
      target_paths: ["@config/CustomApp/skills", "~/extra/skills"],
    };

    expect(
      buildTargetProfileInput(
        {
          accentColor: "#8c909f",
          appKind: "custom",
          displayIcon: "C",
          enabled: true,
          name: "Renamed Multi",
          shortcutEnabled: true,
          targetPath: "~/Library/Application Support/CustomApp/skills",
        },
        multiPathProfile,
      ).target_paths,
    ).toEqual(["@config/CustomApp/skills", "~/extra/skills"]);

    expect(
      buildTargetProfileInput(
        {
          accentColor: "#8c909f",
          appKind: "custom",
          displayIcon: "C",
          enabled: true,
          name: "Custom Multi",
          shortcutEnabled: true,
          targetPath: "~/.config/custom-app/skills",
        },
        multiPathProfile,
      ).target_paths,
    ).toEqual(["~/.config/custom-app/skills", "~/extra/skills"]);
  });

  it("identifies protected default app profiles", () => {
    expect(isDefaultAppProfileId("codex")).toBe(true);
    expect(isDefaultAppProfileId("openclaw")).toBe(true);
    expect(isDefaultAppProfileId("hermes")).toBe(true);
    expect(isDefaultAppProfileId("chatgpt")).toBe(false);
    expect(isDefaultAppProfileId("qwen")).toBe(false);
    expect(isDefaultAppProfileId("team-app")).toBe(false);
  });

  it("seeds default shortcut colors and icons from the shared brand registry", () => {
    expect(
      defaultAppShortcut({ ...profile("claude"), app_kind: "claude" }),
    ).toMatchObject({
      accentColor: "#d97757",
      appKind: "claude",
      displayIcon: "app:claude",
    });
    expect(
      defaultAppShortcut({ ...profile("custom"), app_kind: "custom" }),
    ).toMatchObject({
      accentColor: "#8c909f",
      appKind: "custom",
      displayIcon: "C",
    });
  });
});

function profile(id: string): TargetProfile {
  return {
    app_kind: "custom",
    deployment_strategy: "symlink_to_source",
    enabled: true,
    exclude: {
      groups: [],
      kinds: ["unclassified"],
      path_patterns: [],
      sources: [],
      tags: [],
    },
    id,
    include: {
      groups: [],
      kinds: ["skill"],
      path_patterns: [],
      sources: [],
      tags: [],
    },
    name: id,
    safety: { allow_overwrite: false, allow_remove: false },
    supported_kinds: ["skill"],
    target_paths: [`~/${id}/skills`],
  };
}
