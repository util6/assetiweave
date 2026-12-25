import { describe, expect, it } from "vitest";
import type { ResolvedSkillInvocation } from "../../types";
import {
  formatPromptAsMarkdownWithSkillLinks,
  injectSkillMentionAnchors,
  parseAiwcSkillMentionUri,
} from "./promptSkillMentions";

function mention(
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
    skill_name: "to-spec",
    source_id: "src-1",
    source_name: "team-skills",
    origin_type: "git_repo",
    display_path: "skills/to-spec/SKILL.md",
    ...overrides,
  };
}

describe("promptSkillMentions", () => {
  it("replaces repeated inline mentions with safe anchors and escapes dollar signs against remarkMath", () => {
    const prompt = "先用 $to-spec，再用 $to-spec 和 /compact";
    const first = prompt.indexOf("$to-spec");
    const second = prompt.lastIndexOf("$to-spec");
    const result = injectSkillMentionAnchors(prompt, [
      mention({ char_start: first, char_end: first + 8, occurrence_index: 0 }),
      mention({ char_start: second, char_end: second + 8, occurrence_index: 1 }),
      mention({
        char_start: null,
        char_end: null,
        occurrence_index: 2,
        skill_slug: "xml-only",
        syntax_kind: "codex_xml",
        raw_token: "",
      }),
      mention({
        char_start: prompt.indexOf("/compact"),
        char_end: prompt.indexOf("/compact") + 8,
        skill_slug: "compact",
        status: "unmatched",
      }),
    ]);

    expect(result.inlineMentions).toHaveLength(2);
    expect(result.fallbackMentions.map((item) => item.skill_slug)).toEqual([
      "xml-only",
    ]);
    expect(result.markdownSource).toContain("[\\$to-spec](aiwc://skill-mention/1)");
    expect(result.markdownSource).toContain("[\\$to-spec](aiwc://skill-mention/0)");
    expect(result.markdownSource).toContain("/compact");
    expect(parseAiwcSkillMentionUri("aiwc://skill-mention/1")).toBe(1);
    expect(parseAiwcSkillMentionUri("https://example.com")).toBeNull();
  });

  it("formats resolved inline mentions as dynamic Markdown links without touching ambiguous entries", () => {
    const prompt = "执行 $to-spec 并用 $teach";
    const specStart = prompt.indexOf("$to-spec");
    const teachStart = prompt.indexOf("$teach");
    expect(
      formatPromptAsMarkdownWithSkillLinks(prompt, [
        mention({
          char_start: specStart,
          char_end: specStart + 8,
          display_path: "My Skills (1)/SKILL.md",
        }),
        mention({
          char_start: teachStart,
          char_end: teachStart + 6,
          skill_slug: "teach",
          status: "ambiguous_multi_source",
          display_path: null,
        }),
      ]),
    ).toBe("执行 [$to-spec](<My Skills (1)/SKILL.md>) 并用 $teach");
  });
});
