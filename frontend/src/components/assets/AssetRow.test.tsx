/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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

afterEach(cleanup);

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
    expect(html).not.toContain("data-asset-invocation-metric");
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

  it("renders focal invocation metric only when opted in for skills and stops row toggle propagation", () => {
    const onOpenSkillInvocations = vi.fn();
    const onToggleExpanded = vi.fn();

    render(
      <I18nProvider>
        <AssetRow
          appShortcuts={[]}
          asset={baseSkill}
          expanded={false}
          invocationStats={{
            skill_id: "skill-test",
            turn_count: 6,
            session_count: 2,
            ambiguous_turn_count: 0,
          }}
          invocationTargetSkillId="skill-hidden-copy"
          mountStatuses={[]}
          onOpenSkillInvocations={onOpenSkillInvocations}
          onRevealPath={vi.fn()}
          onToggleExpanded={onToggleExpanded}
          onToggleMount={vi.fn()}
          profiles={[]}
          showInvocationMetric
        />
      </I18nProvider>,
    );

    const metricButton = screen.getByRole("button", {
      name: /release-checklist.*6/i,
    });
    fireEvent.click(metricButton);
    expect(onOpenSkillInvocations).toHaveBeenCalledWith("skill-hidden-copy");
    expect(onToggleExpanded).not.toHaveBeenCalled();
  });

  it("never renders invocation metric for non-skill assets even when opted in", () => {
    render(
      <I18nProvider>
        <AssetRow
          appShortcuts={[]}
          asset={{ ...baseSkill, id: "prompt-1", kind: "prompt" }}
          expanded={false}
          mountStatuses={[]}
          onOpenSkillInvocations={vi.fn()}
          onRevealPath={vi.fn()}
          onToggleExpanded={vi.fn()}
          onToggleMount={vi.fn()}
          profiles={[]}
          showInvocationMetric
        />
      </I18nProvider>,
    );

    expect(
      document.querySelector("[data-asset-invocation-metric]"),
    ).toBeNull();
  });
});
