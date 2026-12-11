use super::*;
use crate::envelope::{ControlPlaneEvent, OrderedEventEnvelope};
use crate::ids::{EventId, ThreadId};
use chrono::Utc;
use futures_executor::block_on;
use std::sync::Arc;

#[test]
fn storage_layout_defaults_to_t3_isolated() {
    assert_eq!(StorageLayout::default(), StorageLayout::AuthOverlay);
    let json = serde_json::to_string(&StorageLayout::NativePrimary).expect("serialize layout");
    assert_eq!(json, "\"native_primary\"");
    let decoded: StorageLayout = serde_json::from_str(&json).expect("deserialize layout");
    assert_eq!(decoded, StorageLayout::NativePrimary);
}

#[test]
fn t3_compat_packer_preserves_clean_raw_input_and_tracks_inline_prefix() {
    let packer = StandardPromptPacker;

    let plain = packer.pack(&PromptPackInput {
        raw_user_input: "Fix failing test".to_string(),
        interaction_mode: InteractionMode::Default,
        handoff_context: None,
        app_context: Vec::new(),
    });
    assert_eq!(plain.inline_context_len, 0);
    assert_eq!(plain.text, "Fix failing test");
    assert_eq!(plain.raw_user_input, "Fix failing test");

    let with_handoff = packer.pack(&PromptPackInput {
        raw_user_input: "Continue step 2".to_string(),
        interaction_mode: InteractionMode::Plan,
        handoff_context: Some("Summary: step 1 completed".to_string()),
        app_context: vec![PromptContextNote {
            key: "workspace".to_string(),
            text: "branch main".to_string(),
        }],
    });
    assert!(with_handoff.inline_context_len > 0);
    assert_eq!(
        &with_handoff.text[with_handoff.inline_context_len..],
        "Continue step 2"
    );
    assert_eq!(with_handoff.raw_user_input, "Continue step 2");
}

struct InMemoryReadModel {
    projected_sequences: Vec<u64>,
}

impl ProjectionContext for InMemoryReadModel {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct RecordingProjector;

#[async_trait]
impl EventProjector for RecordingProjector {
    async fn project(
        &self,
        event: &OrderedEventEnvelope,
        ctx: &mut dyn ProjectionContext,
    ) -> Result<(), ProjectionError> {
        let store = ctx
            .as_any_mut()
            .downcast_mut::<InMemoryReadModel>()
            .ok_or_else(|| ProjectionError::new("recording", "unexpected context type"))?;
        store.projected_sequences.push(event.sequence);
        Ok(())
    }
}

#[test]
fn event_projector_single_method_contract_projects_ordered_envelopes() {
    let projectors: Vec<Arc<dyn EventProjector>> = vec![Arc::new(RecordingProjector)];
    let mut ctx = InMemoryReadModel {
        projected_sequences: Vec::new(),
    };
    let envelope = OrderedEventEnvelope {
        sequence: 42,
        event_id: EventId::parse("evt-42").expect("valid event id"),
        thread_id: Some(ThreadId::parse("thread-1").expect("valid thread id")),
        command_id: None,
        occurred_at: Utc::now(),
        payload: ControlPlaneEvent::Custom {
            kind: "test.projected".to_string(),
            payload: serde_json::json!({ "ok": true }),
        },
    };

    block_on(async {
        for projector in &projectors {
            projector
                .project(&envelope, &mut ctx)
                .await
                .expect("projection succeeds");
        }
    });

    assert_eq!(ctx.projected_sequences, vec![42]);
}
