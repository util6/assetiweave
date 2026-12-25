use super::*;

fn resolved_mention(
    start: i64,
    end: i64,
    slug: &str,
    raw_token: &str,
    display_path: &str,
) -> ResolvedSkillInvocation {
    ResolvedSkillInvocation {
        turn_index: 0,
        occurrence_index: 0,
        char_start: Some(start),
        char_end: Some(end),
        skill_slug: slug.to_string(),
        syntax_kind: "dollar".to_string(),
        raw_token: raw_token.to_string(),
        raw_skill_path: None,
        status: SkillInvocationResolutionStatus::Resolved,
        skill_id: Some(format!("skill-{slug}")),
        skill_name: Some(slug.to_string()),
        source_id: Some("src-1".to_string()),
        source_name: Some("team-skills".to_string()),
        origin_type: Some("git_repo".to_string()),
        display_path: Some(display_path.to_string()),
        git_remote_url: None,
        candidates: Vec::new(),
    }
}

#[test]
fn render_prompt_with_resolved_skill_links_handles_unicode_emoji_and_repeated_mentions() {
    let prompt = "🚀 先用 $to-spec，再跑 $to-spec 和 /tdd";
    let first_start = prompt
        .encode_utf16()
        .collect::<Vec<_>>()
        .windows("$to-spec".len())
        .position(|w| String::from_utf16_lossy(w) == "$to-spec")
        .unwrap() as i64;
    let second_start = prompt.encode_utf16().count() as i64
        - " 和 /tdd".encode_utf16().count() as i64
        - "$to-spec".encode_utf16().count() as i64;
    let tdd_start = prompt.encode_utf16().count() as i64 - "/tdd".encode_utf16().count() as i64;

    let mut ambiguous = resolved_mention(
        tdd_start,
        tdd_start + 4,
        "tdd",
        "/tdd",
        "skills/tdd/SKILL.md",
    );
    ambiguous.status = SkillInvocationResolutionStatus::AmbiguousMultiSource;
    ambiguous.display_path = None;

    let mut non_inline = resolved_mention(0, 1, "xml-only", "", "skills/xml-only/SKILL.md");
    non_inline.char_start = None;
    non_inline.char_end = None;

    let rendered = render_prompt_with_resolved_skill_links(
        prompt,
        &[
            resolved_mention(
                first_start,
                first_start + 8,
                "to-spec",
                "$to-spec",
                "skills/to-spec/SKILL.md",
            ),
            resolved_mention(
                second_start,
                second_start + 8,
                "to-spec",
                "$to-spec",
                "skills/to-spec/SKILL.md",
            ),
            ambiguous,
            non_inline,
        ],
    );
    assert_eq!(
        rendered,
        "🚀 先用 [$to-spec](skills/to-spec/SKILL.md)，再跑 [$to-spec](skills/to-spec/SKILL.md) 和 /tdd"
    );
}

#[test]
fn render_prompt_wraps_paths_containing_spaces_or_parens_and_skips_bad_bounds() {
    let prompt = "用 $my-skill 执行";
    let start = "用 ".encode_utf16().count() as i64;
    let end = start + "$my-skill".encode_utf16().count() as i64;
    let rendered = render_prompt_with_resolved_skill_links(
        prompt,
        &[
            resolved_mention(
                start,
                end,
                "my-skill",
                "$my-skill",
                "/My Skills (1)/SKILL.md",
            ),
            resolved_mention(0, 999, "bad", "$bad", "bad/SKILL.md"),
        ],
    );
    assert_eq!(rendered, "用 [$my-skill](</My Skills (1)/SKILL.md>) 执行");
}
