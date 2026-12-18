import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  TargetProfile,
} from "../../types";
import { AssetMountCard } from "./AssetMountCard";

describe("AssetMountCard", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", {
      getItem: () => "zh",
      setItem: vi.fn(),
    });
    vi.stubGlobal("navigator", { language: "zh-CN" });
  });

  it("uses the app accent color for the mounted confirmation state", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetMountCard
          asset={skillAsset}
          mountStatus={mountedStatus}
          onToggle={vi.fn()}
          profile={profile}
          shortcut={shortcut}
        />
      </I18nProvider>,
    );

    expect(html).toContain("#c15f24");
    expect(html).not.toContain("status-create");
  });

  it("renders the profile display path when no mount status provides one", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetMountCard
          asset={skillAsset}
          onToggle={vi.fn()}
          profile={{
            ...profile,
            display_target_paths: [
              "~/Library/Application Support/CustomApp/skills",
            ],
            target_paths: ["@config/CustomApp/skills"],
          }}
        />
      </I18nProvider>,
    );

    expect(html).toContain("~/Library/Application Support/CustomApp/skills");
    expect(html).not.toContain("@config/CustomApp/skills");
  });

  it("falls back to home-abbreviated target paths without display_target_paths", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetMountCard
          asset={skillAsset}
          onToggle={vi.fn()}
          profile={{ ...profile, target_paths: ["/Users/alice/codex/skills"] }}
        />
      </I18nProvider>,
    );

    expect(html).toContain("~/codex/skills");
    expect(html).not.toContain("undefined");
  });

  it("renders the backend display target instead of the runtime target directory", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetMountCard
          asset={skillAsset}
          mountStatus={{
            ...mountedStatus,
            display_target_dir: "~/.codex/skills",
          }}
          onToggle={vi.fn()}
          profile={profile}
        />
      </I18nProvider>,
    );

    expect(html).toContain("~/.codex/skills");
    expect(html).not.toContain("/tmp/codex/skills");
  });

  it("renders manifest_reference strategy pill, workspace scope pill, and projection path", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetMountCard
          asset={skillAsset}
          mountStatus={{
            ...mountedStatus,
            drift_reason: "legacy symlink detected",
          }}
          onToggle={vi.fn()}
          profile={{
            ...profile,
            id: "antigravity",
            name: "Antigravity",
            app_kind: "antigravity",
            scope: "workspace",
            deployment_strategy: "manifest_reference",
            projection_path: "/workspace/.gemini/skills",
          }}
          shortcut={shortcut}
        />
      </I18nProvider>,
    );

    expect(html).toContain("清单投影");
    expect(html).toContain("工作区");
    expect(html).toContain("/workspace/.gemini/skills");
    expect(html).not.toContain('title="legacy symlink detected"');
  });
});

const skillAsset: Asset = {
  id: "skill-a",
  source_id: "source-a",
  name: "skill-a",
  kind: "skill",
  format: "directory",
  relative_path: "skill-a",
  stored_path: "/tmp/source-a/skill-a",
  entry_file: null,
  description: null,
  content_hash: null,
  discovered_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

const mountedStatus: AssetMountStatus = {
  asset_id: skillAsset.id,
  profile_id: "codex",
  target_dir: "/tmp/codex/skills",
  target_path: "/tmp/codex/skills/skill-a",
  state: "mounted",
  linked_source: skillAsset.stored_path,
};

const profile: TargetProfile = {
  id: "codex",
  name: "Codex",
  app_kind: "codex",
  target_paths: ["/tmp/codex/skills"],
  supported_kinds: ["skill"],
  deployment_strategy: "symlink_to_source",
  enabled: true,
  include: {
    kinds: [],
    tags: [],
    groups: [],
    sources: [],
    path_patterns: [],
  },
  exclude: {
    kinds: [],
    tags: [],
    groups: [],
    sources: [],
    path_patterns: [],
  },
  safety: {
    allow_remove: true,
    allow_overwrite: false,
  },
};

const shortcut: AppShortcut = {
  profileId: profile.id,
  profileName: profile.name,
  appKind: profile.app_kind,
  displayIcon: "C",
  accentColor: "#c15f24",
  enabled: true,
};
