// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { Asset, AssetMountStatus, Source } from "../../types";
import { SourceRow } from "./SourceRow";

describe("SourceRow", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", {
      getItem: () => "zh",
      setItem: vi.fn(),
    });
    vi.stubGlobal("navigator", { language: "zh-CN" });
  });

  it("shows asset edit and delete buttons inside an expanded source", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[asset]}
          busy={false}
          expanded
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={source}
        />
      </I18nProvider>,
    );

    expect(html).toContain('aria-label="编辑资产"');
    expect(html).toContain('aria-label="删除资产"');
  });

  it("renders asset count badge and preserves full scan status in title attribute", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[asset]}
          busy={false}
          expanded={false}
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={{
            ...source,
            last_scan_status: "validated: 1 assets, 0 removed, 0 updated",
          }}
        />
      </I18nProvider>,
    );

    expect(html).toContain("1 个资产");
    expect(html).toContain('title="状态刷新：1 个资产，移除 0，更新 0"');
  });

  it("renders split button when source origin is local_folder and onSplit is provided", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[]}
          busy={false}
          expanded={false}
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onSplit={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={source}
        />
      </I18nProvider>,
    );

    expect(html).toContain('aria-label="拆分为独立 Git 源"');
  });

  it("exposes reveal action via aria-label without native title on path button and truncates path via TruncatedText", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[]}
          busy={false}
          expanded={false}
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={{
            ...source,
            root_path: "/Users/util6/code-space/skills",
          }}
        />
      </I18nProvider>,
    );

    expect(html).toContain(
      '<button aria-label="显示来源目录" class="mt-2 block max-w-full text-left font-mono text-body-sm text-on-surface-variant transition-colors hover:text-primary" type="button"><span class="block min-w-0 truncate">~/code-space/skills</span></button>',
    );
  });

  it("renders git_repo remote URL, branch, sync status, missing_local rehydrate action, and app_local archive hint", () => {
    const onRehydrate = vi.fn();
    render(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[]}
          busy={false}
          expanded={false}
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onRehydrate={onRehydrate}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={{
            ...source,
            source_origin: "git_repo",
            git_remote_url: "https://github.com/util6/agents.git",
            git_branch: "main",
            git_sync_status: "missing_local",
          }}
        />
      </I18nProvider>,
    );

    expect(
      screen.getByText("https://github.com/util6/agents.git"),
    ).toBeDefined();
    expect(screen.getByText("main")).toBeDefined();
    expect(screen.getByText("本地目录缺失")).toBeDefined();
    fireEvent.click(screen.getByRole("button", { name: "一键恢复检出" }));
    expect(onRehydrate).toHaveBeenCalledTimes(1);

    const archiveHtml = renderToStaticMarkup(
      <I18nProvider>
        <SourceRow
          appShortcuts={[]}
          assets={[]}
          busy={false}
          expanded={false}
          expandedAssetIds={new Set()}
          mountStatusesByAssetId={new Map<string, AssetMountStatus[]>()}
          onAssetReveal={vi.fn()}
          onDelete={vi.fn()}
          onDeleteAsset={vi.fn()}
          onEdit={vi.fn()}
          onEditAsset={vi.fn()}
          onReveal={vi.fn()}
          onSetSourceMountProfile={vi.fn()}
          onToggleAsset={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          source={{
            ...source,
            kind: "import",
            source_origin: "app_local",
          }}
        />
      </I18nProvider>,
    );
    expect(archiveHtml).toContain("建议归档至仓库/备份库");
  });
});

const asset: Asset = {
  id: "asset-id",
  source_id: "source-id",
  name: "review-workflow",
  kind: "skill",
  format: "directory",
  relative_path: "review-workflow",
  stored_path: "~/code-space/skills/review-workflow",
  entry_file: null,
  description: null,
  content_hash: null,
  discovered_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

const source: Source = {
  id: "source-id",
  name: "skills",
  kind: "local",
  root_path: "~/code-space/skills",
  scanner_kind: "skill",
  source_origin: "local_folder",
  repo_root: null,
  scan_root: "",
  origin_app_kind: null,
  include_globs: ["**/SKILL.md"],
  exclude_globs: [],
  default_kind: "skill",
  enabled: true,
  priority: 0,
  last_scanned_at: null,
  last_scan_status: null,
};
