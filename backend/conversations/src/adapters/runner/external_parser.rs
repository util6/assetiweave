use crate::adapters::runner::types::{
    AdapterSkippedSession, ConversationAdapterManifest, ConversationSessionDescriptor,
};
use crate::model::NormalizedConversationSession;
use asset_core::contracts::{InfraError, InfraResult};
use serde_json::json;
use serde_json::Value;

pub fn parse_adapter_skipped_session_item(item: Value) -> InfraResult<AdapterSkippedSession> {
    let external_id = item
        .get("external_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            InfraError::external("adapter session_skipped item missing external_id".to_string())
        })?
        .to_string();
    let reason = item
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("skipped")
        .to_string();
    Ok(AdapterSkippedSession {
        external_id,
        reason,
    })
}

pub fn parse_adapter_session_descriptor_item(
    item: Value,
) -> InfraResult<ConversationSessionDescriptor> {
    let descriptor_value = item.get("descriptor").cloned().unwrap_or(item);
    let descriptor: ConversationSessionDescriptor =
        serde_json::from_value(descriptor_value).map_err(InfraError::external)?;
    if descriptor.external_id.trim().is_empty() {
        return Err(InfraError::external(
            "session descriptor external_id is required".to_string(),
        ));
    }
    if descriptor.version_token.trim().is_empty() {
        return Err(InfraError::external(
            "session descriptor version_token is required".to_string(),
        ));
    }
    Ok(descriptor)
}

pub fn validate_normalized_session(
    session: &mut NormalizedConversationSession,
    manifest: Option<&ConversationAdapterManifest>,
) -> InfraResult<usize> {
    if session.external_id.trim().is_empty() {
        return Err(InfraError::external(
            "normalized session external_id is required".to_string(),
        ));
    }
    let mut legacy_cards_upgraded = 0usize;
    for turn in &mut session.turns {
        if turn.prompt.trim().is_empty() {
            return Err(InfraError::external(
                "normalized turn user_text is required".to_string(),
            ));
        }
        for part in &mut turn.parts {
            remove_persisted_shell_projection(part)?;
            if let Some(manifest) = manifest {
                if crate::model::projection::canonicalize_normalized_content_card(
                    part,
                    &manifest.id,
                    manifest.card_contract_version,
                    &manifest.card_kinds,
                )
                .map_err(InfraError::external)?
                {
                    legacy_cards_upgraded += 1;
                }
            }
        }
    }
    Ok(legacy_cards_upgraded)
}

fn remove_persisted_shell_projection(
    part: &mut crate::model::NormalizedConversationPart,
) -> InfraResult<()> {
    let Some(raw) = part
        .metadata_json
        .as_deref()
        .filter(|raw| raw.contains("shell_execution_projection"))
    else {
        return Ok(());
    };
    let mut metadata = serde_json::from_str::<Value>(raw).map_err(InfraError::external)?;
    let Some(metadata_object) = metadata.as_object_mut() else {
        return Ok(());
    };
    if metadata_object
        .remove("shell_execution_projection")
        .is_none()
    {
        return Ok(());
    }
    part.metadata_json = if metadata_object.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&metadata).map_err(InfraError::external)?)
    };
    Ok(())
}

pub fn example_session_detail() -> Value {
    json!({
        "session": {
            "id": "example-session",
            "source_id": "fixture-source",
            "adapter_id": "fixture-external",
            "external_id": "example-session",
            "title": "Example session",
            "project_path": "/tmp/fixture-project",
            "started_at": null,
            "updated_at": null,
            "source_locator": null,
            "source_fingerprint": null,
            "imported_at": "2026-01-01T00:00:00Z",
            "missing": false
        },
        "questions": [{
            "question": {
                "id": "example-question",
                "session_id": "example-session",
                "title": "Example question",
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z"
            },
            "question_turns": [{
                "question_id": "example-question",
                "turn_id": "example-turn",
                "turn_order": 0,
                "assignment_origin": "imported",
                "assigned_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z"
            }],
            "turns": [{
                "id": "example-turn",
                "session_id": "example-session",
                "external_id": "example-turn",
                "turn_index": 0,
                "user_text": "Example question",
                "title": null,
                "started_at": null,
                "ended_at": null,
                "fingerprint": "example",
                "missing": false,
                "imported_at": "2026-01-01T00:00:00Z"
            }],
            "parts": [{
                "id": "example-part",
                "turn_id": "example-turn",
                "part_index": 0,
                "role": "assistant",
                "kind": "text",
                "text": "Example answer",
                "language": null,
                "command": null,
                "cwd": null,
                "status": null,
                "exit_code": null,
                "metadata_json": "{\"content_card\":{\"type\":\"answer\",\"format\":\"markdown\"}}"
            }],
            "projected_content_nodes": [{
                "node_id": "example-part",
                "locator": {
                    "question_id": "example-question",
                    "turn_id": "example-turn",
                    "part_id": "example-part",
                    "node_order": 0
                },
                "question_id": "example-question",
                "turn_id": "example-turn",
                "part_id": "example-part",
                "turn_order": 0,
                "part_order": 0,
                "node_order": 0,
                "node_type": "answer",
                "semantic_role": "answer",
                "renderer": "markdown",
                "role": "assistant",
                "content": "Example answer",
                "language": null,
                "cwd": null,
                "status": null,
                "exit_code": null,
                "source_execution_id": null,
                "command_label": null,
                "translated_content": null,
                "legacy_anchor_ids": ["example-part-answer", "example-part-node-0"]
            }]
        }]
    })
}
