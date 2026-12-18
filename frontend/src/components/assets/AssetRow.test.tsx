import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { Asset } from "../../types";
import { AssetRow } from "./AssetRow";

const baseSkill: Asset = {
  id: "skill-test",
  source_id: "src-1",
  name: "release-checklist",
  kind: "skill",
  format: "directory",
  relative_path: "skills/release-checklist/SKILL.md",
  stored_path: "/assets/skills/release-checklist/SKILL.md",
  entry_file: "SKILL.md",
  description: "Release verification steps",
  discovered_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
};

describe("AssetRow", () => {
  beforeEach(() => {
    vi.stubGlobal("localStorage", {
      getItem: () => "zh",
      setItem: vi.fn(),
    });
    vi.stubGlobal("navigator", { language: "zh-CN" });
  });

  it("renders invocation_mode, budget warning, and scripts/ capsule badges when present", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetRow
          appShortcuts={[]}
          asset={{
            ...baseSkill,
            invocation_mode: "manual_only",
            metadata: {
              entry_bytes: 52000,
              entry_lines: 910,
              exceeds_line_budget: true,
              exceeds_byte_budget: true,
              exceeds_preload_budget: true,
              has_scripts: true,
              has_references: true,
            },
          }}
          expanded={false}
          mountStatuses={[]}
          onRevealPath={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
        />
      </I18nProvider>,
    );

    expect(html).toContain("仅手动 / 触发");
    expect(html).toContain("体积超预算");
    expect(html).toContain("含 scripts/");
    expect(html).toContain("含 references/");
  });

  it("omits optional skill badges for auto mode without budget/script flags", () => {
    const html = renderToStaticMarkup(
      <I18nProvider>
        <AssetRow
          appShortcuts={[]}
          asset={{
            ...baseSkill,
            invocation_mode: "auto",
          }}
          expanded={false}
          mountStatuses={[]}
          onRevealPath={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
        />
      </I18nProvider>,
    );

    expect(html).not.toContain("仅手动 / 触发");
    expect(html).not.toContain("仅模型触发");
    expect(html).not.toContain("体积超预算");
    expect(html).not.toContain("含 scripts/");
  });
});
