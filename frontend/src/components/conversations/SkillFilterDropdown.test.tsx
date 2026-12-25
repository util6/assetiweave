/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import { messages } from "../../i18n/messages";
import type { ConversationSkillInvocationSummary } from "../../types/skillInvocations";
import { SkillFilterDropdown } from "./SkillFilterDropdown";

afterEach(cleanup);

const t: Translator = (key) => messages.zh[key] ?? key;

const skills: ConversationSkillInvocationSummary[] = [
  {
    skill_id: "sk-1",
    skill_name: "to-spec",
    slug: "to-spec",
    source_id: "src-a",
    source_name: "Repo A",
    origin_type: "git_repo",
    display_path: "skills/to-spec/SKILL.md",
    turn_count: 12,
    session_count: 5,
    ambiguous_turn_count: 0,
  },
  {
    skill_id: "sk-2",
    skill_name: "tdd",
    slug: "tdd",
    source_id: "src-a",
    source_name: "Repo A",
    origin_type: "git_repo",
    display_path: "skills/tdd/SKILL.md",
    turn_count: 4,
    session_count: 2,
    ambiguous_turn_count: 1,
  },
];

function openMenu() {
  const trigger = screen.getByRole("button", { name: /Skill 筛选/i });
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false });
}

describe("SkillFilterDropdown", () => {
  it("opens, toggles skill selections, clears filters, and jumps to skill invocations view", async () => {
    const onToggleSkill = vi.fn();
    const onClear = vi.fn();
    const onOpenSkillInvocations = vi.fn();

    render(
      <SkillFilterDropdown
        onClear={onClear}
        onOpenSkillInvocations={onOpenSkillInvocations}
        onToggleSkill={onToggleSkill}
        selectedSkillIds={["sk-1"]}
        skills={skills}
        t={t}
      />,
    );

    openMenu();
    fireEvent.click(await screen.findByText("tdd · Repo A (5)"));
    expect(onToggleSkill).toHaveBeenCalledWith("sk-2");

    fireEvent.click(
      await screen.findByRole("button", {
        name: messages.zh["toolbar.filter.clear"],
      }),
    );
    expect(onClear).toHaveBeenCalledTimes(1);

    fireEvent.click(
      await screen.findByRole("menuitem", { name: "打开 Skill 调用视图" }),
    );
    expect(onOpenSkillInvocations).toHaveBeenCalledTimes(1);
  });
});
