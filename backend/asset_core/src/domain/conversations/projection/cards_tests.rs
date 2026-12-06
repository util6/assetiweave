use super::super::cards_validation::*;
use super::*;
use crate::backend::domain::{
    ConversationCardKindDefinition, ConversationContentCardDescriptor, ConversationPart,
    ConversationPartKind, ConversationPartRole, NormalizedConversationPart,
};

#[test]
fn conversation_card_contract_accepts_app_specific_kind_with_supported_renderer() {
    let part = part_with_metadata(
        r#"{"content_card":{"schema_version":1,"kind":"claude-code.reasoning","semantic_role":"reasoning","renderer":"markdown"}}"#,
    );

    let card = project_conversation_content_card(&part, "claude-code", &[])
        .expect("project card")
        .expect("declared card");

    assert_eq!(card.kind, "claude-code.reasoning");
    assert_eq!(card.semantic_role.as_deref(), Some("reasoning"));
    assert_eq!(card.renderer, ConversationCardRenderer::Markdown);
    assert_eq!(card.body, "Visible body");
    assert_eq!(card.node_id, "part-1");
    assert_eq!(card.adapter_id, "claude-code");
}

#[test]
fn legacy_result_card_without_declaration_falls_back_to_plain() {
    let part = part_with_metadata(
        r#"{"content_card":{"type":"result","format":"plain","suffix":"result"}}"#,
    );

    let card = project_conversation_content_card(&part, "legacy", &[])
        .expect("project card")
        .expect("declared card");

    assert_eq!(card.kind, "result");
    // 名字里的 `result` 不再升级成终端输出；声明或 shell 痕迹才是唯一依据。
    assert_eq!(card.renderer, ConversationCardRenderer::Plain);
    assert_eq!(card.semantic_role, None);
    assert_eq!(card.node_id, "part-1");
    assert_eq!(card.legacy_anchor_ids, vec!["part-1-result"]);
}

#[test]
fn conversation_card_contract_keeps_status_only_result_cards() {
    let mut part = part_with_metadata(
        r#"{"content_card":{"type":"result","format":"plain","suffix":"result"}}"#,
    );
    part.text = None;
    part.status = Some("completed".to_string());
    part.exit_code = Some(0);

    let card = project_conversation_content_card(&part, "legacy", &[])
        .expect("project status-only result")
        .expect("status-only result card");

    assert_eq!(card.body, "");
    assert_eq!(card.status.as_deref(), Some("completed"));
    assert_eq!(card.exit_code, Some(0));
}

#[test]
fn conversation_card_contract_accepts_explicit_diff_renderer() {
    let mut part = normalized_part_with_metadata(r#"{"source_type":"file_change"}"#);
    part.kind = ConversationPartKind::FileChange;
    part.text = Some("diff --git a/a.txt b/a.txt\n@@ -1 +1 @@\n-old\n+new".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "opencode.result".to_string(),
        semantic_role: None,
        renderer: Some("diff".to_string()),
    });
    let declarations = vec![ConversationCardKindDefinition {
        id: "opencode.result".to_string(),
        semantic_role: Some("result".to_string()),
        label: "Result".to_string(),
        default_renderer: "terminal_output".to_string(),
        allowed_renderers: vec!["terminal_output".to_string(), "diff".to_string()],
        icon_hint: None,
        labels: None,
    }];

    validate_normalized_content_card(&part, "opencode", Some(1), &declarations)
        .expect("validate explicit diff card");
    let projected = project_resolved_content_card(
        ConversationCardProjectionSource {
            content_card: part.content_card.as_ref(),
            text: part.text.as_deref(),
            metadata_json: part.metadata_json.as_deref(),
            ..Default::default()
        },
        &declarations,
    )
    .expect("project diff card")
    .expect("diff card");
    assert_eq!(projected.renderer, ConversationCardRenderer::Diff);
}

#[test]
fn conversation_card_contract_preserves_legacy_json_renderer() {
    let part = part_with_metadata(r#"{"content_card":{"type":"tool","format":"json"}}"#);

    let card = project_conversation_content_card(&part, "legacy", &[])
        .expect("project card")
        .expect("declared card");

    assert_eq!(card.renderer, ConversationCardRenderer::Json);
}

#[test]
fn conversation_card_contract_accepts_a_declared_local_path_renderer() {
    let mut part = normalized_part_with_metadata(r#"{"skill_name":"session-exporter"}"#);
    part.role = ConversationPartRole::System;
    part.kind = ConversationPartKind::Metadata;
    part.text = Some("/Users/test/.codex/skills/session-exporter/SKILL.md".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.skill".to_string(),
        semantic_role: None,
        renderer: Some("path".to_string()),
    });
    let declarations = vec![ConversationCardKindDefinition {
        id: "codex.skill".to_string(),
        semantic_role: Some("skill".to_string()),
        label: "Skill".to_string(),
        default_renderer: "path".to_string(),
        allowed_renderers: vec!["path".to_string()],
        icon_hint: Some("book-open".to_string()),
        labels: None,
    }];

    validate_normalized_content_card(&part, "codex", Some(1), &declarations)
        .expect("validate path card");
    let projected = project_resolved_content_card(
        ConversationCardProjectionSource {
            content_card: part.content_card.as_ref(),
            metadata_json: part.metadata_json.as_deref(),
            text: part.text.as_deref(),
            ..ConversationCardProjectionSource::default()
        },
        &declarations,
    )
    .expect("project path card")
    .expect("path card");

    assert_eq!(projected.renderer, ConversationCardRenderer::Path);
    assert_eq!(projected.semantic_role.as_deref(), Some("skill"));
    assert!(projected.body.ends_with("/SKILL.md"));
}

#[test]
fn conversation_card_contract_upgrades_legacy_metadata_to_namespaced_descriptor() {
    let mut part =
        normalized_part_with_metadata(r#"{"content_card":{"type":"answer","format":"markdown"}}"#);
    let declarations = vec![ConversationCardKindDefinition {
        id: "claude-code.answer".to_string(),
        semantic_role: Some("answer".to_string()),
        label: "Answer".to_string(),
        default_renderer: "markdown".to_string(),
        allowed_renderers: vec!["markdown".to_string()],
        icon_hint: None,
        labels: None,
    }];

    canonicalize_normalized_content_card(&mut part, "claude-code", Some(1), &declarations)
        .expect("upgrade legacy descriptor");

    assert_eq!(
        part.content_card,
        Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "claude-code.answer".to_string(),
            semantic_role: Some("answer".to_string()),
            renderer: Some("markdown".to_string()),
        })
    );
    validate_normalized_content_card(&part, "claude-code", Some(1), &declarations)
        .expect("legacy metadata and semantic role remain compatible");
}

#[test]
fn conversation_card_contract_preserves_legacy_type_anchor_after_namespacing() {
    let mut part = part_with_metadata(r#"{"content_card":{"type":"answer","format":"markdown"}}"#);
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "claude-code.answer".to_string(),
        semantic_role: None,
        renderer: Some("markdown".to_string()),
    });
    let definitions = vec![ConversationCardKindDefinition {
        id: "claude-code.answer".to_string(),
        semantic_role: Some("answer".to_string()),
        label: "Answer".to_string(),
        default_renderer: "markdown".to_string(),
        allowed_renderers: vec!["markdown".to_string()],
        icon_hint: None,
        labels: None,
    }];

    let card = project_conversation_content_card(&part, "claude-code", &definitions)
        .expect("project namespaced card")
        .expect("card");

    assert_eq!(
        card.legacy_anchor_ids,
        vec!["part-1-claude-code.answer", "part-1-answer"]
    );
}

#[test]
fn persisted_row_projection_matches_part_projection() {
    let definitions = vec![ConversationCardKindDefinition {
        id: "claude-code.reasoning".to_string(),
        semantic_role: Some("reasoning".to_string()),
        label: "Reasoning".to_string(),
        default_renderer: "markdown".to_string(),
        allowed_renderers: vec!["markdown".to_string()],
        icon_hint: Some("brain".to_string()),
        labels: None,
    }];
    let descriptor = ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "claude-code.reasoning".to_string(),
        semantic_role: None,
        renderer: Some("markdown".to_string()),
    };

    let projected = project_resolved_content_card(
        ConversationCardProjectionSource {
            content_card: Some(&descriptor),
            metadata_json: Some(r#"{"source_type":"thinking"}"#),
            text: Some("Compare both paths"),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
        },
        &definitions,
    )
    .expect("project persisted card")
    .expect("card");

    assert_eq!(projected.kind, "claude-code.reasoning");
    assert_eq!(projected.semantic_role.as_deref(), Some("reasoning"));
    assert_eq!(projected.renderer, ConversationCardRenderer::Markdown);
    assert_eq!(projected.body, "Compare both paths");
}

#[test]
fn historical_shell_projection_metadata_does_not_split_the_raw_part() {
    let mut part = part_with_metadata(
        r#"{"shell_execution_projection":{"schema_version":1,"nodes":[{"command":"rg TODO","command_label":"inspect"},{"command":"git status --short","command_label":"status"}]}}"#,
    );
    part.role = ConversationPartRole::Tool;
    part.kind = ConversationPartKind::Command;
    part.text = None;
    part.command = Some("printf '--- inspect ---'; rg TODO; git status --short".to_string());
    part.source_execution_id = Some("execution-1".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.command".to_string(),
        semantic_role: None,
        renderer: Some("command".to_string()),
    });

    let cards = project_conversation_content_cards(&part, "codex", &[])
        .expect("project raw Codex shell Part");

    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].node_id, "part-1");
    assert_eq!(cards[0].part_id, "part-1");
    assert_eq!(
        cards[0].body,
        "printf '--- inspect ---'; rg TODO; git status --short"
    );
    assert_eq!(cards[0].command_label, None);
    assert_eq!(cards[0].source_execution_id.as_deref(), Some("execution-1"));
}

#[test]
fn conversation_card_contract_rejects_structured_legacy_semantic_conflict() {
    let mut part =
        normalized_part_with_metadata(r#"{"content_card":{"type":"answer","format":"markdown"}}"#);
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "fixture.reasoning".to_string(),
        semantic_role: None,
        renderer: Some("markdown".to_string()),
    });
    let declarations = vec![ConversationCardKindDefinition {
        id: "fixture.reasoning".to_string(),
        semantic_role: Some("reasoning".to_string()),
        label: "Reasoning".to_string(),
        default_renderer: "markdown".to_string(),
        allowed_renderers: vec!["markdown".to_string()],
        icon_hint: None,
        labels: None,
    }];

    let error = validate_normalized_content_card(&part, "fixture", Some(1), &declarations)
        .expect_err("different legacy semantics must conflict");

    assert!(matches!(error, ProjectionError::LegacyConflict { .. }));
    assert!(error.contains("conflicts with legacy metadata"));
}

#[test]
fn conversation_card_contract_rejects_invalid_new_kind_at_adapter_boundary() {
    let part = normalized_part_with_metadata(
        r#"{"content_card":{"schema_version":1,"kind":"Invalid Kind","presentation":{"renderer":"plain"}}}"#,
    );

    let error = validate_normalized_content_card(&part, "fixture", None, &[])
        .expect_err("invalid adapter-declared kind must fail validation");

    assert!(matches!(error, ProjectionError::InvalidCardKind { .. }));
    assert!(error.contains("content card kind"));
}

#[test]
fn conversation_card_contract_rejects_unknown_new_renderer_but_reads_history_safely() {
    let metadata = r#"{"content_card":{"schema_version":1,"kind":"future-card","presentation":{"renderer":"future-ui"}}}"#;
    let normalized = normalized_part_with_metadata(metadata);
    let error = validate_normalized_content_card(&normalized, "fixture", None, &[])
        .expect_err("unsupported new renderer must fail validation");
    assert!(matches!(error, ProjectionError::UnsupportedRenderer { .. }));
    assert!(error.contains("unsupported conversation card renderer"));

    let historical = part_with_metadata(metadata);
    let card = project_conversation_content_card(&historical, "future", &[])
        .expect("historical projection must stay readable")
        .expect("historical card");
    assert_eq!(card.kind, "future-card");
    assert_eq!(card.renderer, ConversationCardRenderer::Plain);
}

#[test]
fn conversation_card_contract_accepts_undeclared_namespaced_kind_without_inventing_role() {
    let mut part = normalized_part_with_metadata(r#"{"source_type":"tool"}"#);
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "antigravity.ambient".to_string(),
        semantic_role: None,
        renderer: Some("compact_action".to_string()),
    });

    validate_normalized_content_card(&part, "antigravity", Some(1), &[])
        .expect("undeclared namespaced kind should pass open validation");

    let card = project_resolved_content_card(
        ConversationCardProjectionSource {
            content_card: part.content_card.as_ref(),
            text: part.text.as_deref(),
            metadata_json: part.metadata_json.as_deref(),
            ..Default::default()
        },
        &[],
    )
    .expect("project card")
    .expect("declared card");

    assert_eq!(card.kind, "antigravity.ambient");
    assert_eq!(card.renderer, ConversationCardRenderer::CompactAction);
    // 未声明的卡片不得由名字推断语义角色：缺失就是缺失，等聚合层按声明补齐。
    assert_eq!(card.semantic_role, None);
}

#[test]
fn historical_cards_do_not_infer_semantic_role_from_card_name() {
    for kind in ["tool", "command", "code", "result"] {
        let part = part_with_metadata(&format!(
            r#"{{"content_card":{{"type":"{kind}","format":"plain"}}}}"#
        ));

        let card = project_conversation_content_card(&part, "legacy", &[])
            .expect("project historical card")
            .expect("historical card");

        assert_eq!(card.kind, kind);
        assert_eq!(
            card.semantic_role, None,
            "card kind {kind} must not invent a semantic role"
        );
    }
}

#[test]
fn historical_answer_card_still_converges_to_the_turn_answer_role() {
    let part = part_with_metadata(r#"{"content_card":{"type":"answer","format":"markdown"}}"#);

    let card = project_conversation_content_card(&part, "legacy", &[])
        .expect("project historical answer card")
        .expect("historical answer card");

    assert_eq!(card.kind, "answer");
    assert_eq!(card.semantic_role.as_deref(), Some("answer"));
    assert_eq!(card.renderer, ConversationCardRenderer::Markdown);

    // 旧包命名空间形式同样收敛：`<adapter>.answer` 仍是轮次最终回答。
    let namespaced =
        part_with_metadata(r#"{"content_card":{"type":"chatgpt-web.answer","format":"markdown"}}"#);
    let card = project_conversation_content_card(&namespaced, "chatgpt-web", &[])
        .expect("project namespaced legacy answer card")
        .expect("namespaced historical answer card");
    assert_eq!(card.semantic_role.as_deref(), Some("answer"));
}

#[test]
fn conversation_card_contract_accepts_subagent_tree_and_accordion_renderers() {
    let mut part = normalized_part_with_metadata(r#"{}"#);
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "antigravity.subagent_step".to_string(),
        semantic_role: Some("subagent".to_string()),
        renderer: Some("subagent_tree".to_string()),
    });

    validate_normalized_content_card(&part, "antigravity", Some(1), &[])
        .expect("validate subagent_tree card");

    let card = project_resolved_content_card(
        ConversationCardProjectionSource {
            content_card: part.content_card.as_ref(),
            text: part.text.as_deref(),
            metadata_json: part.metadata_json.as_deref(),
            ..Default::default()
        },
        &[],
    )
    .expect("project card")
    .expect("declared card");
    assert_eq!(card.renderer, ConversationCardRenderer::SubagentTree);
    assert_eq!(card.semantic_role.as_deref(), Some("subagent"));
}

#[test]
fn conversation_card_contract_ignores_parts_without_a_card_declaration() {
    let mut part = part_with_metadata(r#"{"source_type":"assistant"}"#);
    part.metadata_json = Some(r#"{"source_type":"assistant"}"#.to_string());

    assert!(project_conversation_content_card(&part, "legacy", &[])
        .expect("project undeclared part")
        .is_none());
}

fn part_with_metadata(metadata: &str) -> ConversationPart {
    ConversationPart {
        id: "part-1".to_string(),
        turn_id: "turn-1".to_string(),
        part_index: 0,
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some("Visible body".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: None,
        metadata_json: Some(metadata.to_string()),
        translated_text: None,
        signal: None,
        tool_name: None,
        file_path: None,
    }
}

fn normalized_part_with_metadata(metadata: &str) -> NormalizedConversationPart {
    let part = part_with_metadata(metadata);
    NormalizedConversationPart {
        role: part.role,
        kind: part.kind,
        text: part.text,
        language: part.language,
        command: part.command,
        cwd: part.cwd,
        status: part.status,
        exit_code: part.exit_code,
        command_label: part.command_label,
        source_execution_id: part.source_execution_id,
        content_card: part.content_card,
        metadata_json: part.metadata_json,
    }
}

fn declared_kind(
    id: &str,
    semantic_role: Option<&str>,
    renderer: &str,
) -> ConversationCardKindDefinition {
    ConversationCardKindDefinition {
        id: id.to_string(),
        semantic_role: semantic_role.map(str::to_string),
        label: id.to_string(),
        default_renderer: renderer.to_string(),
        allowed_renderers: vec![renderer.to_string()],
        icon_hint: None,
        labels: None,
    }
}

#[test]
fn card_declared_only_in_the_adapter_manifest_drives_role_and_renderer() {
    // 只在清单里声明、任何硬编码名单都不认识的卡片也必须完整还原。
    let declarations = vec![declared_kind("antigravity.mcp", Some("mcp"), "markdown")];
    let mut part = part_with_metadata(r#"{"server":"filesystem"}"#);
    part.role = ConversationPartRole::Tool;
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "antigravity.mcp".to_string(),
        semantic_role: None,
        renderer: None,
    });

    let card = project_conversation_content_card(&part, "antigravity", &declarations)
        .expect("project mcp card")
        .expect("declared card");

    assert_eq!(card.kind, "antigravity.mcp");
    assert_eq!(card.semantic_role.as_deref(), Some("mcp"));
    assert_eq!(card.renderer, ConversationCardRenderer::Markdown);
}

#[test]
fn declaration_lookup_normalizes_underscores_and_case() {
    let declarations = vec![declared_kind(
        "codex.file-change",
        Some("file-change"),
        "diff",
    )];
    let mut part = part_with_metadata(r#"{}"#);
    part.role = ConversationPartRole::Tool;
    part.text = Some("+ added".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.file_change".to_string(),
        semantic_role: None,
        renderer: None,
    });

    let card = project_conversation_content_card(&part, "codex", &declarations)
        .expect("project normalized kind")
        .expect("declared card");

    assert_eq!(card.semantic_role.as_deref(), Some("file-change"));
    assert_eq!(card.renderer, ConversationCardRenderer::Diff);
}

#[test]
fn declaration_lookup_matches_a_normalized_semantic_role() {
    let declarations = vec![declared_kind(
        "codex.file-change",
        Some("file_change"),
        "diff",
    )];
    let mut part = part_with_metadata(r#"{}"#);
    part.role = ConversationPartRole::Tool;
    part.text = Some("+ added".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "legacy.patch".to_string(),
        semantic_role: Some("file-change".to_string()),
        renderer: None,
    });

    let card = project_conversation_content_card(&part, "codex", &declarations)
        .expect("project semantic-role match")
        .expect("declared card");

    // 数据显式声明的语义角色原样保留，声明只补渲染器。
    assert_eq!(card.semantic_role.as_deref(), Some("file-change"));
    assert_eq!(card.renderer, ConversationCardRenderer::Diff);
}

#[test]
fn sibling_cards_sharing_a_semantic_role_keep_their_own_declared_renderer() {
    let declarations = vec![
        declared_kind("codex.skill", Some("skill"), "path"),
        declared_kind("codex.skill-content", Some("skill"), "markdown"),
    ];

    let mut path_part = part_with_metadata(r#"{}"#);
    path_part.role = ConversationPartRole::System;
    path_part.kind = ConversationPartKind::Metadata;
    path_part.text = Some("/Users/test/.codex/skills/exporter/SKILL.md".to_string());
    path_part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.skill".to_string(),
        semantic_role: None,
        renderer: None,
    });

    let mut markdown_part = part_with_metadata(r#"{}"#);
    markdown_part.role = ConversationPartRole::System;
    markdown_part.kind = ConversationPartKind::Metadata;
    markdown_part.text = Some("# Skill".to_string());
    markdown_part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.skill-content".to_string(),
        semantic_role: None,
        renderer: None,
    });

    let path_card = project_conversation_content_card(&path_part, "codex", &declarations)
        .expect("project skill path card")
        .expect("path card");
    let markdown_card = project_conversation_content_card(&markdown_part, "codex", &declarations)
        .expect("project skill content card")
        .expect("markdown card");

    assert_eq!(path_card.semantic_role.as_deref(), Some("skill"));
    assert_eq!(markdown_card.semantic_role.as_deref(), Some("skill"));
    assert_eq!(path_card.renderer, ConversationCardRenderer::Path);
    assert_eq!(markdown_card.renderer, ConversationCardRenderer::Markdown);
}

#[test]
fn undeclared_legacy_cards_only_fall_back_on_shell_evidence() {
    // 名字像命令但没有 shell 执行痕迹：保持 Plain，不得被误判成 Command。
    let mut named_command = part_with_metadata(r#"{"content_card":{"type":"x.command"}}"#);
    named_command.role = ConversationPartRole::Tool;
    let card = project_conversation_content_card(&named_command, "legacy", &[])
        .expect("project named command")
        .expect("named command card");
    assert_eq!(card.renderer, ConversationCardRenderer::Plain);

    // 有 shell 执行痕迹（command 字段存在）：回退 Command。
    let mut shell_trace = part_with_metadata(r#"{"content_card":{"type":"x.command"}}"#);
    shell_trace.role = ConversationPartRole::Tool;
    shell_trace.kind = ConversationPartKind::Tool;
    shell_trace.text = None;
    shell_trace.command = Some("rg TODO".to_string());
    let card = project_conversation_content_card(&shell_trace, "legacy", &[])
        .expect("project shell trace")
        .expect("shell trace card");
    assert_eq!(card.renderer, ConversationCardRenderer::Command);
    assert_eq!(card.body, "rg TODO");
}

#[test]
fn declared_default_renderer_never_overrides_an_explicit_renderer() {
    let declarations = vec![
        declared_kind("codex.result", Some("result"), "terminal_output"),
        declared_kind("codex.result-diff", Some("result"), "diff"),
    ];
    let mut part = part_with_metadata(r#"{}"#);
    part.role = ConversationPartRole::Tool;
    part.text = Some("@@ -1 +1 @@".to_string());
    part.content_card = Some(ConversationContentCardDescriptor {
        schema_version: 1,
        kind: "codex.result-diff".to_string(),
        semantic_role: None,
        renderer: Some("diff".to_string()),
    });

    let card = project_conversation_content_card(&part, "codex", &declarations)
        .expect("project explicit diff")
        .expect("declared card");

    assert_eq!(card.renderer, ConversationCardRenderer::Diff);
    assert_eq!(card.semantic_role.as_deref(), Some("result"));
}
