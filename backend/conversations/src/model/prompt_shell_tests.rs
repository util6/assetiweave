use super::*;

#[test]
fn strips_pure_agents_md_shell_closed_and_truncated() {
    let closed = "# AGENTS.md instructions for /Users/demo/repo\n\n<INSTRUCTIONS>\nRule 1\nRule 2\n</INSTRUCTIONS>\n";
    let folded = strip_prompt_system_shells(closed);
    assert!(
        folded.starts_with("[folded: AGENTS.md (") && folded.ends_with(" chars)]"),
        "unexpected folded marker: {folded}"
    );
    assert!(folded.len() < 120);

    let truncated =
        "# AGENTS.md instructions for /Users/demo/repo\n\n<INSTRUCTIONS>\nLots of instructions...";
    let folded_trunc = strip_prompt_system_shells(truncated);
    assert!(
        folded_trunc.starts_with("[folded: AGENTS.md ("),
        "expected truncated AGENTS.md to fold, got: {folded_trunc}"
    );
}

#[test]
fn keeps_real_user_text_after_agents_md_and_xml_shells() {
    let mixed = "# AGENTS.md instructions for /Users/demo/repo\n\n<INSTRUCTIONS>\nAlways use Rust.\n</INSTRUCTIONS>\n\nReal question about SQLite locks";
    assert_eq!(
        strip_prompt_system_shells(mixed),
        "Real question about SQLite locks"
    );

    let env_mixed = "<environment_context>\n<cwd>/repo</cwd>\n</environment_context>\nFix bug #491";
    assert_eq!(strip_prompt_system_shells(env_mixed), "Fix bug #491");

    let t3_mixed = "<t3_code_instructions>\nInternal rules\n</t3_code_instructions>\n\n<user_request>\nHello world\n</user_request>";
    assert_eq!(strip_prompt_system_shells(t3_mixed), "Hello world");

    let reminder_mixed =
        "<system-reminder data-role=\"team-context\">\n# Teammate\n</system-reminder>\nDo task X";
    assert_eq!(strip_prompt_system_shells(reminder_mixed), "Do task X");

    let cb_mixed = "<cb_summary>\nVery long summary\n</cb_summary>\nContinue refactoring";
    assert_eq!(strip_prompt_system_shells(cb_mixed), "Continue refactoring");
}

#[test]
fn folds_pure_codex_internal_context_and_truncated_cb_summary() {
    let codex = "<codex_internal_context source=\"goal\">\nContinue working toward the goal.\n</codex_internal_context>";
    let folded = strip_prompt_system_shells(codex);
    assert!(
        folded.starts_with("[folded: codex_internal_context (") && folded.ends_with(" chars)]"),
        "unexpected codex fold: {folded}"
    );

    let trunc_cb = "<cb_summary>\nSummary of conversation so far...";
    let folded_cb = strip_prompt_system_shells(trunc_cb);
    assert!(
        folded_cb.starts_with("[folded: cb_summary ("),
        "unexpected cb_summary fold: {folded_cb}"
    );
}

#[test]
fn leaves_normal_prose_mentioning_agents_md_untouched() {
    let prose = "Please update AGENTS.md to document the new short ID contract.";
    assert_eq!(strip_prompt_system_shells(prose), prose);

    let plain = "Why does sqlite return 517? Check <tag>example</tag>.";
    assert_eq!(strip_prompt_system_shells(plain), plain);
}

#[test]
fn handles_multibyte_utf8_around_angle_brackets_without_panicking() {
    let zh_mixed = "请修复 <environment_context>ctx</environment_context> 并发锁问题";
    assert_eq!(strip_prompt_system_shells(zh_mixed), "请修复  并发锁问题");

    let zh_plain = "请检查 <unknown> 节点状态";
    assert_eq!(strip_prompt_system_shells(zh_plain), zh_plain);
}
