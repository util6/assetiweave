use super::super::id::derive_part_id;
use super::super::projection::cards_validation::legacy_answer_semantic_role;
use super::super::{
    ConversationContentCardDescriptor, ConversationPart, ConversationPartKind, ConversationPartRole,
};
use super::types::{normalized_semantic_role, TriadPart, TurnProcess};

/// Restores a full ordered list of ConversationPart domain models from the 3-part triad
/// (prompt, process, response) and database parts.
pub fn merge_turn_triad(
    adapter_id: &str,
    prefix: &str,
    turn_id: &str,
    _prompt: &str,
    process: Option<&TurnProcess>,
    response: Option<&str>,
    parts: &[TriadPart],
) -> Vec<ConversationPart> {
    let mut restored = Vec::new();

    // 1. 还原 process.items 为命令零件
    if let Some(p) = process {
        for item in &p.items {
            // 子代理委派锚点的 item 只是过程链上的跳转指针（content 是子会话主键），
            // 锚点正文由 parts 还原，不能被当成命令零件重复造一份。
            if item.kind == "subagent" {
                continue;
            }
            let part_id = derive_part_id(prefix, turn_id, item.seq);
            let cwd = item.cwd.clone().or_else(|| p.cwd.clone());
            let source_execution_id = Some(format!("exec-{turn_id}-{}", item.seq));

            restored.push(ConversationPart {
                id: part_id,
                turn_id: turn_id.to_string(),
                part_index: item.seq,
                role: ConversationPartRole::Tool,
                kind: ConversationPartKind::Command,
                text: item.summary.clone(),
                language: None,
                command: item.content.clone(),
                cwd,
                status: item.status.clone(),
                exit_code: item.exit_code,
                command_label: item.label.clone(),
                source_execution_id,
                content_card: Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: item.kind.clone(),
                    renderer: None,
                    semantic_role: None,
                }),
                metadata_json: None,
                translated_text: item.translated_text.clone(),
                signal: item.signal.clone(),
                tool_name: None,
                file_path: None,
            });
        }
    }

    // 2. 还原保留的中间过程零件
    for p in parts {
        let part_id = derive_part_id(prefix, turn_id, p.part_index);
        let mut language = None;
        let mut cwd = None;
        let mut signal = None;
        let mut tool_name = None;
        let mut file_path = None;
        let mut status = None;
        let mut exit_code = None;
        let mut source_execution_id = None;
        let mut command_label = None;
        let mut semantic_role = None;
        let mut renderer = None;

        if let Some(ref attrs_str) = p.attrs_json {
            if let Ok(serde_json::Value::Object(map)) =
                serde_json::from_str::<serde_json::Value>(attrs_str)
            {
                if let Some(exec_id) = map
                    .get("source_execution_id")
                    .or_else(|| map.get("exec_id"))
                    .and_then(|v| v.as_str())
                {
                    source_execution_id = Some(exec_id.to_string());
                } else if let Some(cmd_seq) = map.get("cmd_seq").and_then(|v| v.as_i64()) {
                    source_execution_id = Some(format!("exec-{turn_id}-{cmd_seq}"));
                }
                if let Some(c) = map.get("cwd").and_then(|v| v.as_str()) {
                    cwd = Some(c.to_string());
                }
                if let Some(lang) = map.get("language").and_then(|v| v.as_str()) {
                    language = Some(lang.to_string());
                }
                if let Some(sig) = map.get("signal").and_then(|v| v.as_str()) {
                    signal = Some(sig.to_string());
                }
                if let Some(t) = map.get("tool_name").and_then(|v| v.as_str()) {
                    tool_name = Some(t.to_string());
                }
                if let Some(f) = map.get("file_path").and_then(|v| v.as_str()) {
                    file_path = Some(f.to_string());
                }
                if let Some(lbl) = map.get("command_label").and_then(|v| v.as_str()) {
                    command_label = Some(lbl.to_string());
                }
                if let Some(st) = map.get("status").and_then(|v| v.as_str()) {
                    status = Some(st.to_string());
                }
                if let Some(code) = map.get("exit_code").and_then(|v| v.as_i64()) {
                    exit_code = Some(code as i32);
                }
                if let Some(r) = map.get("semantic_role").and_then(|v| v.as_str()) {
                    semantic_role = Some(r.to_string());
                }
                if let Some(r) = map.get("renderer").and_then(|v| v.as_str()) {
                    renderer = Some(r.to_string());
                }
            }
        }

        if source_execution_id.is_none() && prefix == "web-record-part" {
            if let Some(p_proc) = process {
                let matched_seq = p_proc
                    .items
                    .iter()
                    .filter(|item| item.seq < p.part_index)
                    .map(|item| item.seq)
                    .max()
                    .or_else(|| p_proc.items.last().map(|i| i.seq));
                if let Some(cmd_seq) = matched_seq {
                    source_execution_id = Some(format!("exec-{turn_id}-{cmd_seq}"));
                }
            }
        }

        let card_kind = if prefix == "web-record-part" {
            if p.kind == "answer" {
                format!("{adapter_id}.answer")
            } else if p.kind == "process" {
                format!("{adapter_id}.result")
            } else {
                p.kind.clone()
            }
        } else {
            p.kind.clone()
        };

        let kind_lower = p.kind.to_ascii_lowercase();
        // 优先依据 `attrs_json` 中的显式 `semantic_role` 还原内部 `ConversationPartKind` 结构枚举；
        // 仅当历史入库零件缺少该字段时才以原始 `p.kind` 尾段兜底还原内部结构，
        // 绝不自行构造 `content_card.semantic_role`（由投影层按适配器清单声明补齐）。
        let semantic_key = semantic_role.as_deref().map(normalized_semantic_role);
        let semantic_is = |role: &str| semantic_key.as_deref() == Some(role);
        let (role, kind) = if prefix == "web-record-part" {
            if p.kind == "answer" {
                (ConversationPartRole::Assistant, ConversationPartKind::Text)
            } else {
                (ConversationPartRole::Tool, ConversationPartKind::Tool)
            }
        } else if semantic_is("command") {
            (ConversationPartRole::Tool, ConversationPartKind::Command)
        } else if semantic_is("reasoning")
            || semantic_is("answer")
            || kind_lower.ends_with(".reasoning")
            || kind_lower == "reasoning"
            || legacy_answer_semantic_role(&p.kind).is_some()
        {
            (ConversationPartRole::Assistant, ConversationPartKind::Text)
        } else if semantic_is("file-change")
            || kind_lower.ends_with(".file-change")
            || kind_lower.ends_with(".file_change")
            || kind_lower == "file-change"
            || kind_lower == "file_change"
        {
            (ConversationPartRole::Tool, ConversationPartKind::FileChange)
        } else if semantic_is("code") {
            (
                ConversationPartRole::Assistant,
                ConversationPartKind::CodeBlock,
            )
        } else if semantic_is("subagent")
            || kind_lower.ends_with(".subagent")
            || kind_lower == "subagent"
        {
            (ConversationPartRole::Tool, ConversationPartKind::Subagent)
        } else if semantic_is("skill")
            || kind_lower.ends_with(".skill")
            || kind_lower == "skill"
            || kind_lower.ends_with(".prompt_envelope")
            || kind_lower == "prompt_envelope"
        {
            (ConversationPartRole::System, ConversationPartKind::Metadata)
        } else {
            (ConversationPartRole::Tool, ConversationPartKind::Tool)
        };

        let (text, command) = if kind == ConversationPartKind::Command {
            (None, p.content.clone())
        } else {
            (p.content.clone(), None)
        };

        restored.push(ConversationPart {
            id: part_id,
            turn_id: turn_id.to_string(),
            part_index: p.part_index,
            role,
            kind,
            text,
            language,
            command,
            cwd,
            status,
            exit_code,
            command_label,
            source_execution_id,
            content_card: Some(ConversationContentCardDescriptor {
                schema_version: 1,
                kind: card_kind,
                renderer,
                semantic_role,
            }),
            // 委派锚点的全部语义（子会话主键 / 角色 / 标题 / 汇报摘要）都只在 attrs 里，
            // 没有对应的强类型列；其余零件的 attrs 已逐项提升为字段，无需再回传原始载荷。
            metadata_json: (kind == ConversationPartKind::Subagent)
                .then(|| p.attrs_json.clone())
                .flatten(),
            translated_text: p.translated_text.clone(),
            signal,
            tool_name,
            file_path,
        });
    }

    // 3. 还原末尾唯一最终回答
    if let Some(resp) = response {
        if !resp.trim().is_empty() {
            let max_existing_seq = restored.iter().map(|p| p.part_index).max().unwrap_or(-1);
            let resp_seq = process
                .and_then(|p| p.response_seq)
                .unwrap_or(max_existing_seq + 1);

            let part_id = derive_part_id(prefix, turn_id, resp_seq);
            let content_card = if prefix == "web-record-part" {
                Some(ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: format!("{adapter_id}.answer"),
                    renderer: None,
                    semantic_role: None,
                })
            } else {
                process
                    .and_then(|p| p.response_card_kind.clone())
                    .as_ref()
                    .map(|k| ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: k.clone(),
                        renderer: None,
                        semantic_role: None,
                    })
            };

            restored.push(ConversationPart {
                id: part_id,
                turn_id: turn_id.to_string(),
                part_index: resp_seq,
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(resp.to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card,
                metadata_json: None,
                translated_text: process.and_then(|p| p.response_translated_text.clone()),
                signal: process.and_then(|p| p.response_signal.clone()),
                tool_name: None,
                file_path: None,
            });
        }
    }

    // 4. 按原始序号升序排序
    restored.sort_by_key(|p| p.part_index);
    restored
}
