use super::*;
use crate::model::projection::{project_content_nodes_for_part, project_conversation_content_card};
use crate::model::{
    derive_conversation_part_id, ConversationCardKindDefinition, ConversationContentCardDescriptor,
    ConversationPartKind, ConversationPartRole, NormalizedConversationPart,
};

fn sample_card_kinds() -> Vec<ConversationCardKindDefinition> {
    vec![
        ConversationCardKindDefinition {
            id: "codex.command".to_string(),
            semantic_role: None,
            label: "Command".to_string(),
            default_renderer: "command".to_string(),
            allowed_renderers: vec!["command".to_string()],
            icon_hint: None,
            labels: None,
        },
        ConversationCardKindDefinition {
            id: "codex.result".to_string(),
            semantic_role: None,
            label: "Result".to_string(),
            default_renderer: "result".to_string(),
            allowed_renderers: vec!["result".to_string()],
            icon_hint: None,
            labels: None,
        },
        ConversationCardKindDefinition {
            id: "codex.reasoning".to_string(),
            semantic_role: None,
            label: "Reasoning".to_string(),
            default_renderer: "markdown".to_string(),
            allowed_renderers: vec!["markdown".to_string()],
            icon_hint: None,
            labels: None,
        },
        ConversationCardKindDefinition {
            id: "codex.answer".to_string(),
            semantic_role: None,
            label: "Answer".to_string(),
            default_renderer: "markdown".to_string(),
            allowed_renderers: vec!["markdown".to_string()],
            icon_hint: None,
            labels: None,
        },
        ConversationCardKindDefinition {
            id: "codex.file-change".to_string(),
            semantic_role: None,
            label: "File Change".to_string(),
            default_renderer: "diff".to_string(),
            allowed_renderers: vec!["diff".to_string()],
            icon_hint: None,
            labels: None,
        },
    ]
}

#[test]
fn test_split_drops_duplicate_user_parts() {
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::User,
            kind: ConversationPartKind::Text,
            text: Some("重复用户提问".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codebuddy.user".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("这是最终回答".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.answer".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    let triad = split_normalized_turn("codex", "原始提问", &raw_parts);
    assert_eq!(triad.prompt, "原始提问");
    assert_eq!(triad.response.as_deref(), Some("这是最终回答"));
    assert!(triad.parts.is_empty(), "重复 user 零件不应保留在 parts 中");
}

#[test]
fn test_split_aggregates_commands_and_hoists_common_cwd() {
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("vfox --version".to_string()),
            cwd: Some("/workspace/project".to_string()),
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: Some("检查版本".to_string()),
            source_execution_id: Some("exec-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: Some(r#"{"signal":"ambient"}"#.to_string()),
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: Some("测试失败摘要".to_string()),
            language: None,
            command: Some("cargo test".to_string()),
            cwd: Some("/workspace/project".to_string()),
            status: Some("failed".to_string()),
            exit_code: Some(101),
            command_label: Some("运行测试".to_string()),
            source_execution_id: Some("exec-2".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    let triad = split_normalized_turn("codex", "跑测试", &raw_parts);
    let process = triad.process.expect("应产出 process");
    assert_eq!(process.cwd.as_deref(), Some("/workspace/project"));
    assert_eq!(process.items.len(), 2);

    // 第一个成功命令：exit_code 0 和 status completed 被省略，cwd 与顶层一致被省略
    let item1 = &process.items[0];
    assert_eq!(item1.seq, 0);
    assert_eq!(item1.content.as_deref(), Some("vfox --version"));
    assert_eq!(item1.label.as_deref(), Some("检查版本"));
    assert_eq!(item1.signal.as_deref(), Some("ambient"));
    assert_eq!(item1.cwd, None);
    assert_eq!(item1.exit_code, None);
    assert_eq!(item1.status, None);

    // 第二个失败命令：保留 exit_code 101 与 status failed
    let item2 = &process.items[1];
    assert_eq!(item2.seq, 1);
    assert_eq!(item2.content.as_deref(), Some("cargo test"));
    assert_eq!(item2.label.as_deref(), Some("运行测试"));
    assert_eq!(item2.exit_code, Some(101));
    assert_eq!(item2.status.as_deref(), Some("failed"));
    assert_eq!(item2.summary.as_deref(), Some("测试失败摘要"));
}

#[test]
fn test_split_absorbs_empty_result_and_drops_it() {
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("cargo build".to_string()),
            cwd: Some("/app".to_string()),
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: Some("编译".to_string()),
            source_execution_id: Some("call_abc123".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 空壳 .result 携带非零 exit_code 1
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("   ".to_string()), // 空白视为 None
            language: None,
            command: None,
            cwd: None,
            status: Some("failed".to_string()),
            exit_code: Some(1),
            command_label: None,
            source_execution_id: Some("call_abc123".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.result".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    let triad = split_normalized_turn("codex", "构建", &raw_parts);
    assert!(triad.parts.is_empty(), "空壳 .result 必须被彻底丢弃");

    let process = triad.process.expect("必须有 process");
    assert_eq!(process.items.len(), 1);
    let cmd = &process.items[0];
    assert_eq!(
        cmd.exit_code,
        Some(1),
        "空壳 result 的非零 exit_code 应回填至对应命令"
    );
    assert_eq!(cmd.status.as_deref(), Some("failed"), "失败 status 应回填");
}

#[test]
fn test_split_links_non_empty_result_with_cmd_seq_and_purges_forbidden_attrs() {
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("npm test".to_string()),
            cwd: Some("/app".to_string()),
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: Some("单元测试".to_string()),
            source_execution_id: Some("exec_456".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 带报错正文的非空 .result
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("Error: 3 tests failed".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: Some("failed".to_string()),
            exit_code: Some(1),
            command_label: None,
            source_execution_id: Some("exec_456".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.result".to_string(),
                renderer: Some("result_renderer".to_string()),
                semantic_role: Some("status".to_string()),
            }),
            metadata_json: Some(r#"{"exec_id":"exec_456","payload_policy_version":1}"#.to_string()),
        },
    ];

    let triad = split_normalized_turn("codex", "测试", &raw_parts);
    assert_eq!(triad.parts.len(), 1, "非空 .result 应保留在 parts 中");
    let result_part = &triad.parts[0];
    assert_eq!(result_part.part_index, 1);
    assert_eq!(
        result_part.content.as_deref(),
        Some("Error: 3 tests failed")
    );

    let attrs_str = result_part
        .attrs_json
        .as_deref()
        .expect("应生成 attrs_json");
    let attrs: serde_json::Value = serde_json::from_str(attrs_str).unwrap();

    // 断言包含 cmd_seq 且指向命令 seq 0
    assert_eq!(attrs.get("cmd_seq").and_then(|v| v.as_i64()), Some(0));
    assert_eq!(attrs.get("exit_code").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(attrs.get("status").and_then(|v| v.as_str()), Some("failed"));

    // 断言禁止出现的键均不存在
    assert!(attrs.get("exec_id").is_none());
    assert!(attrs.get("call_id").is_none());
    assert!(attrs.get("renderer").is_none());
    assert!(attrs.get("semantic_role").is_none());
    assert!(attrs.get("payload_policy_version").is_none());
}

#[test]
fn test_split_separates_intermediate_reasoning_and_final_response() {
    let raw_parts = vec![
        // 中途思考播报 1（出现在命令之前）
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("我正在检查环境配置...".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.answer".to_string(), // 旧误标为 .answer
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 命令
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("git status".to_string()),
            cwd: Some("/repo".to_string()),
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 中途思考播报 2（夹在命令之后但并非末尾）
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("我发现代码树很干净，准备输出分析...".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.reasoning".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 文件变更
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::FileChange,
            text: Some("diff --git a/foo b/foo".to_string()),
            language: Some("diff".to_string()),
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.file-change".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        // 轮次末尾唯一最终回答
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("全部检查已完成，一切正常。".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.answer".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    let triad = split_normalized_turn("codex", "检查仓库", &raw_parts);
    assert_eq!(
        triad.response.as_deref(),
        Some("全部检查已完成，一切正常。")
    );
    let process = triad.process.expect("必须有 process");
    assert_eq!(
        process.response_seq,
        Some(4),
        "末尾回答序号记入 process.response_seq"
    );

    // 中间 parts 包含：原 part 0（纠偏为 reasoning）、原 part 2（reasoning）、原 part 3（file-change）
    assert_eq!(triad.parts.len(), 3);
    assert_eq!(triad.parts[0].part_index, 0);
    assert_eq!(
        triad.parts[0].kind, "codex.reasoning",
        "中途伪 answer 归位为 reasoning"
    );
    assert_eq!(
        triad.parts[0].content.as_deref(),
        Some("我正在检查环境配置...")
    );

    assert_eq!(triad.parts[1].part_index, 2);
    assert_eq!(triad.parts[1].kind, "codex.reasoning");

    assert_eq!(triad.parts[2].part_index, 3);
    assert_eq!(triad.parts[2].kind, "codex.file-change");
}

#[test]
fn test_roundtrip_merge_and_content_node_projection_equivalence() {
    let prefix = "conversation-part";
    let turn_id = "turn-test-123";
    let adapter_id = "codex";
    let card_kinds = sample_card_kinds();

    // 构造一个交错的完整轮次：思考 -> 命令 0 -> 报错结果 1 -> 文件变更 2 -> 最终回答 3
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("开始执行任务".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.reasoning".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("cargo test --lib".to_string()),
            cwd: Some("/repo".to_string()),
            status: Some("failed".to_string()),
            exit_code: Some(101),
            command_label: Some("测试".to_string()),
            source_execution_id: Some("call-cmd-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("FAILED: 1 test panicked".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: Some("failed".to_string()),
            exit_code: Some(101),
            command_label: None,
            source_execution_id: Some("call-cmd-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.result".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::FileChange,
            text: Some("+ fixed code".to_string()),
            language: Some("diff".to_string()),
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.file-change".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("任务已完成。".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.answer".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    // 1. 执行拆分
    let triad = split_normalized_turn(adapter_id, "运行测试", &raw_parts);

    // 2. 执行读取向归并还原
    let restored_parts = merge_turn_triad(
        adapter_id,
        prefix,
        turn_id,
        &triad.prompt,
        triad.process.as_ref(),
        triad.response.as_deref(),
        &triad.parts,
    );

    assert_eq!(restored_parts.len(), 5, "应完整还原 5 个原始零件");

    // 3. 逐个验证还原后的序号、ID 及配对
    for (expected_idx, part) in restored_parts.iter().enumerate() {
        assert_eq!(part.part_index as usize, expected_idx);
        let expected_id = derive_conversation_part_id(turn_id, expected_idx as i64);
        assert_eq!(part.id, expected_id, "8 位短 ID / part_id 必须精确一致");
    }

    // 验证命令与结果的 source_execution_id 关联
    let cmd_part = &restored_parts[1];
    let result_part = &restored_parts[2];
    assert!(cmd_part.source_execution_id.is_some());
    assert_eq!(
        cmd_part.source_execution_id, result_part.source_execution_id,
        "命令与报错结果必须拥有相同的配对 source_execution_id 供前端折叠"
    );

    // 4. 投影为 ConversationContentNode
    let mut all_nodes = Vec::new();
    for part in &restored_parts {
        let card = project_conversation_content_card(part, adapter_id, &card_kinds)
            .expect("投影卡片不应报错")
            .expect("卡片必须存在");
        let candidate = card.into();
        let nodes = project_content_nodes_for_part(0, part, &[candidate]);
        all_nodes.extend(nodes);
    }

    assert_eq!(all_nodes.len(), 5);
    assert_eq!(all_nodes[0].node_type, "codex.reasoning");
    assert_eq!(all_nodes[1].node_type, "codex.command");
    assert_eq!(all_nodes[2].node_type, "codex.result");
    assert_eq!(all_nodes[3].node_type, "codex.file-change");
    assert_eq!(all_nodes[4].node_type, "codex.answer");

    assert_eq!(
        all_nodes[1].source_execution_id,
        all_nodes[2].source_execution_id
    );
    assert!(all_nodes[1].source_execution_id.is_some());
}

#[test]
fn test_subagent_triad_roundtrip_with_commands_cards_and_response() {
    let adapter_id = "codex";
    let prefix = "codex";
    let turn_id = "subagent-turn-001";
    let card_kinds = sample_card_kinds();

    let subagent_prompt =
        "Subagent delegation: investigate benchmark bottlenecks across worker threads";

    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Analyzing thread allocation and memory locks...".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.reasoning".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("cargo test -p asset_core --release".to_string()),
            cwd: Some("/workspace".to_string()),
            status: Some("success".to_string()),
            exit_code: Some(0),
            command_label: Some("Execute release tests".to_string()),
            source_execution_id: Some("subagent-exec-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Text,
            text: Some("All 45 tests passed without contention.".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: Some("success".to_string()),
            exit_code: Some(0),
            command_label: None,
            source_execution_id: Some("subagent-exec-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.result".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::FileChange,
            text: Some("Diff summary: thread pool lock contention reduced by 40%".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.file-change".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("Subagent report: Bottlenecks resolved and verified.".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "codex.answer".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    // 1. Split turn triad
    let triad = split_normalized_turn(adapter_id, subagent_prompt, &raw_parts);
    assert_eq!(
        triad.prompt, subagent_prompt,
        "Subagent delegation prompt preserved"
    );
    assert_eq!(
        triad.response.as_deref(),
        Some("Subagent report: Bottlenecks resolved and verified."),
        "Subagent final answer preserved as response"
    );
    assert!(triad.process.is_some(), "Process items preserved");

    // 2. Merge turn triad
    let restored_parts = merge_turn_triad(
        adapter_id,
        prefix,
        turn_id,
        &triad.prompt,
        triad.process.as_ref(),
        triad.response.as_deref(),
        &triad.parts,
    );
    assert_eq!(
        restored_parts.len(),
        5,
        "All 5 subagent parts faithfully restored"
    );

    // Check indices and IDs
    for (i, p) in restored_parts.iter().enumerate() {
        assert_eq!(p.part_index as usize, i);
        assert_eq!(p.turn_id, turn_id);
    }

    // Check command and result pairing
    let cmd = &restored_parts[1];
    let res = &restored_parts[2];
    assert_eq!(
        cmd.command.as_deref(),
        Some("cargo test -p asset_core --release")
    );
    assert_eq!(cmd.source_execution_id, res.source_execution_id);

    // 3. Project content cards
    let mut all_nodes = Vec::new();
    for part in &restored_parts {
        let card = project_conversation_content_card(part, adapter_id, &card_kinds)
            .expect("Card projection succeeds")
            .expect("Card exists");
        let candidate = card.into();
        let nodes = project_content_nodes_for_part(0, part, &[candidate]);
        all_nodes.extend(nodes);
    }
    assert_eq!(all_nodes.len(), 5);
    assert_eq!(all_nodes[0].node_type, "codex.reasoning");
    assert_eq!(all_nodes[1].node_type, "codex.command");
    assert_eq!(all_nodes[2].node_type, "codex.result");
    assert_eq!(all_nodes[3].node_type, "codex.file-change");
    assert_eq!(all_nodes[4].node_type, "codex.answer");
}

#[test]
fn test_promote_trailing_assistant_output_recovers_subagent_report() {
    let text_part = |role: ConversationPartRole, kind: ConversationPartKind, text: &str| {
        NormalizedConversationPart {
            role,
            kind,
            text: Some(text.to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: None,
        }
    };
    let command_part = NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Command,
        text: None,
        language: None,
        command: Some("cargo test -p asset_core".to_string()),
        cwd: None,
        status: Some("success".to_string()),
        exit_code: Some(0),
        command_label: Some("Run tests".to_string()),
        source_execution_id: Some("exec-1".to_string()),
        content_card: None,
        metadata_json: None,
    };

    // 汇报落在尾随工具执行之前，三段式规则取不到最终回答
    let parts = vec![
        text_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            "正在核对锁顺序",
        ),
        text_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            "子代理汇报：未发现锁顺序反转。",
        ),
        command_part,
    ];
    let mut triad = split_normalized_turn("codex", "审计并发", &parts);
    assert_eq!(triad.response, None, "尾随工具执行时三段式不会产出最终回答");

    triad.promote_trailing_assistant_output(&parts);
    assert_eq!(
        triad.response.as_deref(),
        Some("子代理汇报：未发现锁顺序反转。"),
        "兜底必须取最后一段助手输出"
    );
    assert!(
        triad
            .parts
            .iter()
            .all(|part| part.content.as_deref() != Some("子代理汇报：未发现锁顺序反转。")),
        "提升为 response 的内容不能同时残留在 parts 中"
    );

    // 纯 reasoning 片段不是汇报，不得被提升为 response
    let reasoning_only = NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::Text,
        text: Some("只是推理过程".to_string()),
        language: None,
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "codex.reasoning".to_string(),
            renderer: None,
            semantic_role: None,
        }),
        metadata_json: None,
    };
    let reasoning_parts = vec![
        reasoning_only,
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("ls".to_string()),
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: Some("exec-2".to_string()),
            content_card: None,
            metadata_json: None,
        },
    ];
    let mut reasoning_triad = split_normalized_turn("codex", "审计并发", &reasoning_parts);
    reasoning_triad.promote_trailing_assistant_output(&reasoning_parts);
    assert_eq!(
        reasoning_triad.response, None,
        "reasoning 片段不能冒充子代理汇报"
    );

    // 已经取到最终回答时不得改写
    let mut direct = split_normalized_turn(
        "codex",
        "审计并发",
        &[text_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            "子代理汇报",
        )],
    );
    assert_eq!(direct.response.as_deref(), Some("子代理汇报"));
    direct.promote_trailing_assistant_output(&[text_part(
        ConversationPartRole::Assistant,
        ConversationPartKind::Text,
        "别的输出",
    )]);
    assert_eq!(direct.response.as_deref(), Some("子代理汇报"));
}

#[test]
fn test_turn_process_sparse_fields_and_is_empty() {
    let empty_process = TurnProcess::default();
    assert!(empty_process.is_empty());

    let with_title = TurnProcess {
        title: Some("Subagent Task".to_string()),
        ..TurnProcess::default()
    };
    assert!(!with_title.is_empty());
    let json = serde_json::to_string(&with_title).unwrap();
    assert_eq!(json, r#"{"title":"Subagent Task"}"#);

    let with_subagent = TurnProcess {
        turn_kind: Some("subagent".to_string()),
        agent_role: Some("researcher".to_string()),
        parent_turn_id: Some("turn-parent-1".to_string()),
        ..TurnProcess::default()
    };
    assert!(!with_subagent.is_empty());
    let json_sub = serde_json::to_string(&with_subagent).unwrap();
    assert!(json_sub.contains(r#""turn_kind":"subagent""#));
    assert!(json_sub.contains(r#""agent_role":"researcher""#));
    assert!(json_sub.contains(r#""parent_turn_id":"turn-parent-1""#));
    assert!(!json_sub.contains(r#""title""#));
    assert!(!json_sub.contains(r#""cwd""#));
    assert!(!json_sub.contains(r#""items""#));

    let deserialized: TurnProcess = serde_json::from_str(&json_sub).unwrap();
    assert_eq!(deserialized.turn_kind.as_deref(), Some("subagent"));
    assert_eq!(deserialized.agent_role.as_deref(), Some("researcher"));
    assert_eq!(
        deserialized.parent_turn_id.as_deref(),
        Some("turn-parent-1")
    );
    assert_eq!(deserialized.title, None);
}

#[test]
fn test_split_does_not_rebind_tool_or_ambient_parts_to_prior_command_seq() {
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Command,
            text: None,
            language: None,
            command: Some("git status".to_string()),
            cwd: Some("/repo".to_string()),
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: Some("Git status".to_string()),
            source_execution_id: Some("cmd-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "antigravity.command".to_string(),
                renderer: Some("command".to_string()),
                semantic_role: Some("command".to_string()),
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("Read /repo/src/lib.rs#L1-50".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: Some("completed".to_string()),
            exit_code: Some(0),
            command_label: None,
            source_execution_id: Some("ambient-batch-1".to_string()),
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "antigravity.ambient".to_string(),
                renderer: Some("compact_action".to_string()),
                semantic_role: Some("ambient".to_string()),
            }),
            metadata_json: Some(r#"{"signal":"ambient","tool_name":"read_file"}"#.to_string()),
        },
    ];

    let triad = split_normalized_turn("antigravity", "检查", &raw_parts);
    assert_eq!(triad.parts.len(), 1);
    let ambient = &triad.parts[0];
    assert_eq!(ambient.kind, "antigravity.ambient");
    let attrs: serde_json::Value =
        serde_json::from_str(ambient.attrs_json.as_deref().unwrap()).unwrap();
    assert!(
        attrs.get("cmd_seq").is_none(),
        "ambient/tool part must not inherit prior shell cmd_seq"
    );
    assert_eq!(
        attrs.get("signal").and_then(|v| v.as_str()),
        Some("ambient")
    );
    assert_eq!(
        attrs.get("renderer").and_then(|v| v.as_str()),
        Some("compact_action")
    );
    assert_eq!(
        attrs.get("semantic_role").and_then(|v| v.as_str()),
        Some("ambient")
    );
}

#[test]
fn test_split_does_not_treat_a_card_name_as_a_shell_command() {
    // 只有名字像命令、既无命令字段、也无 `command` 语义角色：不得被拆成 process 命令。
    let raw_parts = vec![
        NormalizedConversationPart {
            role: ConversationPartRole::Tool,
            kind: ConversationPartKind::Tool,
            text: Some("legacy payload".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "legacy.command".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind: ConversationPartKind::Text,
            text: Some("最终回答".to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: "legacy.answer".to_string(),
                renderer: None,
                semantic_role: None,
            }),
            metadata_json: None,
        },
    ];

    let triad = split_normalized_turn("legacy", "提问", &raw_parts);

    assert_eq!(
        triad.response.as_deref(),
        Some("最终回答"),
        "旧式 *.answer 仍收敛为轮次最终回答"
    );
    assert!(
        triad
            .process
            .as_ref()
            .map(|p| p.items.is_empty())
            .unwrap_or(true),
        "名字带 command 但没有 shell 痕迹的零件不得进入命令链"
    );
    assert_eq!(triad.parts.len(), 1);
    assert_eq!(triad.parts[0].kind, "legacy.command");
}

#[test]
fn test_split_uses_declared_semantic_role_instead_of_the_card_name() {
    // 声明驱动：语义角色为 command 的卡片即使名字不含 command，也应归位为命令链。
    let raw_parts = vec![NormalizedConversationPart {
        role: ConversationPartRole::Tool,
        kind: ConversationPartKind::Tool,
        text: None,
        language: None,
        command: Some("cargo build".to_string()),
        cwd: Some("/app".to_string()),
        status: Some("completed".to_string()),
        exit_code: Some(0),
        command_label: None,
        source_execution_id: Some("exec-1".to_string()),
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "codex.shell".to_string(),
            renderer: None,
            semantic_role: Some("command".to_string()),
        }),
        metadata_json: None,
    }];

    let triad = split_normalized_turn("codex", "构建", &raw_parts);

    let process = triad.process.expect("必须有 process");
    assert_eq!(process.items.len(), 1);
    assert_eq!(process.items[0].kind, "codex.shell");
}

#[test]
fn test_split_and_merge_preserve_custom_card_kind_for_file_change_part() {
    let raw_parts = vec![NormalizedConversationPart {
        role: ConversationPartRole::Assistant,
        kind: ConversationPartKind::FileChange,
        text: Some("--- a/src/lib.rs\n+++ b/src/lib.rs".to_string()),
        language: Some("diff".to_string()),
        command: None,
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: Some(ConversationContentCardDescriptor {
            schema_version: 1,
            kind: "custom.patch".to_string(),
            renderer: Some("diff".to_string()),
            semantic_role: Some("file-change".to_string()),
        }),
        metadata_json: None,
    }];

    let triad = split_normalized_turn("custom", "patch", &raw_parts);
    assert_eq!(triad.parts.len(), 1);
    assert_eq!(triad.parts[0].kind, "custom.patch");

    let restored = merge_turn_triad(
        "custom",
        "conversation-part",
        "turn-custom-1",
        &triad.prompt,
        triad.process.as_ref(),
        triad.response.as_deref(),
        &triad.parts,
    );
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].kind, ConversationPartKind::FileChange);
    let card = restored[0]
        .content_card
        .as_ref()
        .expect("restored content_card");
    assert_eq!(card.kind, "custom.patch");
    assert_eq!(card.semantic_role.as_deref(), Some("file-change"));
}

#[allow(clippy::too_many_arguments)]
fn make_triad_input_part(
    role: ConversationPartRole,
    kind: ConversationPartKind,
    text: Option<&str>,
    command: Option<&str>,
    card_kind: Option<&str>,
    semantic_role: Option<&str>,
    metadata_json: Option<&str>,
) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role,
        kind,
        text: text.map(str::to_string),
        language: None,
        command: command.map(str::to_string),
        cwd: None,
        status: None,
        exit_code: None,
        command_label: None,
        source_execution_id: None,
        content_card: card_kind.map(|kind| ConversationContentCardDescriptor {
            schema_version: 1,
            kind: kind.to_string(),
            renderer: None,
            semantic_role: semantic_role.map(str::to_string),
        }),
        metadata_json: metadata_json.map(str::to_string),
    }
}

#[test]
fn test_explicit_is_final_answer_beats_trailing_tool_and_interruption_results() {
    let parts = vec![
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("这是适配器显式声明的最终回答。"),
            None,
            Some("codex.answer"),
            None,
            Some(r#"{"is_final_answer":true}"#),
        ),
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("我继续检查一下环境。"),
            None,
            Some("codex.reasoning"),
            None,
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Command,
            None,
            Some("git status"),
            Some("codex.command"),
            None,
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Tool,
            Some("working tree clean"),
            None,
            Some("codex.result"),
            None,
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Tool,
            Some("是否继续执行后续步骤？"),
            None,
            Some("codex.ask_user"),
            None,
            None,
        ),
    ];

    let triad = split_normalized_turn("codex", "检查仓库", &parts);
    assert_eq!(
        triad.response.as_deref(),
        Some("这是适配器显式声明的最终回答。"),
        "显式 is_final_answer 不得被尾随工具或中断提问降级"
    );
    let process = triad.process.expect("必须有 process");
    assert_eq!(process.response_seq, Some(0));
    assert_eq!(process.items.len(), 1);
    assert_eq!(process.items[0].seq, 2);

    let retained_indices: Vec<i64> = triad.parts.iter().map(|p| p.part_index).collect();
    assert_eq!(retained_indices, vec![1, 3, 4]);
    assert_eq!(triad.parts[0].kind, "codex.reasoning");
    assert_eq!(triad.parts[1].kind, "codex.result");
    assert_eq!(triad.parts[2].kind, "codex.ask_user");
    assert!(
        triad
            .parts
            .iter()
            .all(|p| p.part_index != 0
                && p.content.as_deref() != Some("这是适配器显式声明的最终回答。")),
        "显式最终回答不得重复出现在 triad.parts"
    );
}

#[test]
fn test_explicit_final_answer_on_command_is_not_duplicated_in_process_items() {
    let parts = vec![make_triad_input_part(
        ConversationPartRole::Tool,
        ConversationPartKind::Command,
        None,
        Some("echo final"),
        Some("codex.command"),
        None,
        Some(r#"{"is_final_answer":true}"#),
    )];

    let triad = split_normalized_turn("codex", "命令回答", &parts);
    assert_eq!(triad.response.as_deref(), Some("echo final"));
    let process = triad.process.expect("必须有 process 记录 response_seq");
    assert_eq!(process.response_seq, Some(0));
    assert!(
        process.items.is_empty(),
        "已提升为 response 的命令零件不得重复进入 process.items"
    );
    assert!(triad.parts.is_empty());
}

#[test]
fn test_multiple_explicit_final_answers_pick_last_and_degrade_earlier() {
    let parts = vec![
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("较早的草稿回答"),
            None,
            Some("codex.answer"),
            None,
            Some(r#"{"is_final_answer":true}"#),
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Command,
            None,
            Some("cargo test"),
            Some("codex.command"),
            None,
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("最后一个显式最终回答"),
            None,
            Some("codex.answer"),
            None,
            Some(r#"{"is_final_answer":true}"#),
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Tool,
            Some("test result: ok"),
            None,
            Some("codex.result"),
            None,
            None,
        ),
    ];

    let triad = split_normalized_turn("codex", "跑测试", &parts);
    assert_eq!(triad.response.as_deref(), Some("最后一个显式最终回答"));
    let process = triad.process.expect("必须有 process");
    assert_eq!(process.response_seq, Some(2));
    assert_eq!(process.items.len(), 1);
    assert_eq!(process.items[0].seq, 1);

    let retained_indices: Vec<i64> = triad.parts.iter().map(|p| p.part_index).collect();
    assert_eq!(retained_indices, vec![0, 3]);
    assert_eq!(triad.parts[0].kind, "codex.reasoning");
    assert_eq!(triad.parts[0].content.as_deref(), Some("较早的草稿回答"));
    assert_eq!(triad.parts[1].kind, "codex.result");
}

#[test]
fn test_legacy_answer_before_command_is_never_promoted_without_explicit_flag() {
    let with_metadata_string_true = vec![
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("我打算先看下配置"),
            None,
            Some("codex.answer"),
            None,
            Some(r#"{"is_final_answer":"true"}"#),
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Command,
            None,
            Some("cat config.toml"),
            Some("codex.command"),
            None,
            None,
        ),
    ];
    let triad = split_normalized_turn("codex", "看看配置", &with_metadata_string_true);
    assert_eq!(
        triad.response, None,
        "非布尔 true 的 is_final_answer 不构成显式声明，命令之前的 answer 不得被误提"
    );
    assert_eq!(triad.parts.len(), 1);
    assert_eq!(triad.parts[0].part_index, 0);
    assert_eq!(triad.parts[0].kind, "codex.reasoning");

    let legacy_only = vec![
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("我正在检查环境配置..."),
            None,
            Some("codex.answer"),
            Some("answer"),
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Command,
            None,
            Some("git status"),
            Some("codex.command"),
            None,
            None,
        ),
    ];
    let triad = split_normalized_turn("codex", "检查", &legacy_only);
    assert_eq!(
        triad.response, None,
        "旧式 codex.answer（即使 semantic_role=answer）位于命令之前时不得被提为 response"
    );
    assert_eq!(triad.parts.len(), 1);
    assert_eq!(triad.parts[0].part_index, 0);
    assert_eq!(triad.parts[0].kind, "codex.reasoning");

    let legacy_with_trailing_answer = vec![
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("先说明计划"),
            None,
            Some("codex.answer"),
            Some("answer"),
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Tool,
            ConversationPartKind::Command,
            None,
            Some("git status"),
            Some("codex.command"),
            None,
            None,
        ),
        make_triad_input_part(
            ConversationPartRole::Assistant,
            ConversationPartKind::Text,
            Some("最终回答在命令之后"),
            None,
            Some("codex.answer"),
            None,
            None,
        ),
    ];
    let triad = split_normalized_turn("codex", "检查", &legacy_with_trailing_answer);
    assert_eq!(triad.response.as_deref(), Some("最终回答在命令之后"));
    let process = triad.process.expect("必须有 process");
    assert_eq!(process.response_seq, Some(2));
    assert_eq!(triad.parts.len(), 1);
    assert_eq!(triad.parts[0].part_index, 0);
    assert_eq!(triad.parts[0].kind, "codex.reasoning");
}
