/* @vitest-environment jsdom */

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import { messages } from "../../i18n/messages";
import type { ResolvedSkillInvocation } from "../../types";
import { PromptSkillPill } from "./PromptSkillPill";

afterEach(cleanup);

const t: Translator = (key) => messages.zh[key] ?? key;

function resolvedMention(
  overrides: Partial<ResolvedSkillInvocation> = {},
): ResolvedSkillInvocation {
  return {
    turn_index: 0,
    occurrence_index: 0,
    char_start: 0,
    char_end: 8,
    skill_slug: "to-spec",
    syntax_kind: "dollar",
    raw_token: "$to-spec",
    status: "resolved",
    skill_id: "skill-1",
    skill_name: "To Spec",
    source_id: "src-1",
    source_name: "team-skills",
    origin_type: "git_repo",
    display_path: "skills/to-spec/SKILL.md",
    git_remote_url: "github.com/util6/team-skills",
    ...overrides,
  };
}

describe("PromptSkillPill", () => {
  it("opens resolved popover with source, path, copy, and detail navigation", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    const onOpenSkillDetail = vi.fn();

    render(
      <PromptSkillPill
        label="$to-spec"
        mention={resolvedMention()}
        onOpenSkillDetail={onOpenSkillDetail}
        t={t}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "$to-spec" }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByText("team-skills")).toBeTruthy();
    expect(screen.getByText("github.com/util6/team-skills")).toBeTruthy();
    expect(screen.getByText("skills/to-spec/SKILL.md")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "复制路径" }));
    expect(writeText).toHaveBeenCalledWith("skills/to-spec/SKILL.md");

    fireEvent.click(screen.getByRole("button", { name: "查看 Skill 详情" }));
    expect(onOpenSkillDetail).toHaveBeenCalledWith("skill-1");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("renders ambiguous multi-source candidates, switches copied label, and closes on Escape", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    render(
      <PromptSkillPill
        label="$tdd"
        mention={resolvedMention({
          skill_slug: "tdd",
          raw_token: "$tdd",
          status: "ambiguous_multi_source",
          skill_id: null,
          display_path: null,
          git_remote_url: null,
          candidates: [
            {
              skill_id: "s1",
              skill_name: "tdd",
              slug: "tdd",
              source_id: "src-a",
              source_name: "repo-a",
              origin_type: "git_repo",
              display_path: "a/tdd/SKILL.md",
              git_remote_url: "github.com/util6/repo-a",
            },
            {
              skill_id: "s2",
              skill_name: "tdd",
              slug: "tdd",
              source_id: "src-b",
              source_name: "repo-b",
              origin_type: "git_repo",
              display_path: "b/tdd/SKILL.md",
              git_remote_url: "github.com/util6/repo-b",
            },
          ],
        })}
        t={t}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "$tdd" }));
    expect(screen.getByText("多源同名待确认")).toBeTruthy();
    expect(screen.getByText("repo-a")).toBeTruthy();
    expect(screen.getByText("repo-b")).toBeTruthy();
    expect(screen.getByText("github.com/util6/repo-a")).toBeTruthy();

    const copyButtons = screen.getAllByRole("button", { name: "复制路径" });
    await act(async () => {
      fireEvent.click(copyButtons[0]!);
    });
    expect(writeText).toHaveBeenCalledWith("a/tdd/SKILL.md");
    expect(screen.getByRole("button", { name: "已复制路径" })).toBeTruthy();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("renders needs_remapping popover and triggers optional remap callback", () => {
    const onRequestRemap = vi.fn();
    const mention = resolvedMention({
      skill_slug: "local-only",
      raw_token: "$local-only",
      status: "needs_remapping",
      skill_id: null,
      display_path: null,
      raw_skill_path: "/other-pc/local-only/SKILL.md",
    });

    render(
      <PromptSkillPill
        label="$local-only"
        mention={mention}
        onRequestRemap={onRequestRemap}
        t={t}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "$local-only" }));
    expect(screen.getByText("待重映射")).toBeTruthy();
    expect(screen.getByText("/other-pc/local-only/SKILL.md")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重新映射路径" }));
    expect(onRequestRemap).toHaveBeenCalledWith(mention);
  });

  it("opens on hover and stays open when clicked to pin until Escape", () => {
    vi.useFakeTimers();
    try {
      const { container } = render(
        <PromptSkillPill
          label="$to-spec"
          mention={resolvedMention()}
          t={t}
        />,
      );
      const root = container.querySelector(
        '[data-skill-pill-slug="to-spec"]',
      )!;
      fireEvent.mouseEnter(root);
      expect(screen.getByRole("dialog")).toBeTruthy();

      // Leaving without pinning closes after short grace delay.
      fireEvent.mouseLeave(root);
      act(() => {
        vi.advanceTimersByTime(200);
      });
      expect(screen.queryByRole("dialog")).toBeNull();

      // Clicking pins the popover open across mouseLeave.
      fireEvent.click(screen.getByRole("button", { name: "$to-spec" }));
      fireEvent.mouseLeave(root);
      act(() => {
        vi.advanceTimersByTime(200);
      });
      expect(screen.getByRole("dialog")).toBeTruthy();

      fireEvent.keyDown(document, { key: "Escape" });
      expect(screen.queryByRole("dialog")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
