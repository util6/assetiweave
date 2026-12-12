use std::sync::{Arc, Mutex};

use agent_contracts::{
    DriverKind, ManagedConversationStream, ManagedConversationStreamPort,
    ManagedConversationStreamPortError, ProviderInstanceConfig, ProviderInstanceId, StorageLayout,
};
use async_trait::async_trait;

use super::*;
use crate::test_support::TestService;

/// Recording double for the narrow managed-stream port.
#[derive(Default)]
struct RecordingPort {
    registered: Mutex<Vec<ManagedConversationStream>>,
    unregistered: Mutex<Vec<ProviderInstanceId>>,
}

#[async_trait]
impl ManagedConversationStreamPort for RecordingPort {
    async fn register_managed_stream(
        &self,
        stream: ManagedConversationStream,
    ) -> Result<(), ManagedConversationStreamPortError> {
        self.registered.lock().expect("lock").push(stream);
        Ok(())
    }

    async fn unregister_managed_stream(
        &self,
        instance_id: &ProviderInstanceId,
    ) -> Result<(), ManagedConversationStreamPortError> {
        self.unregistered
            .lock()
            .expect("lock")
            .push(instance_id.clone());
        Ok(())
    }
}

fn config(id: &str, driver: DriverKind, layout: StorageLayout) -> ProviderInstanceConfig {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("valid id"), driver);
    config.storage_layout = layout;
    config
}

#[tokio::test]
async fn the_native_default_slot_can_be_disabled_but_never_deleted() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(
            config("codex", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("create");

    // Disabling is allowed.
    let disabled = ts
        .service
        .set_instance_enabled(&record.config.instance_id, false)
        .await
        .expect("disable");
    assert!(!disabled.config.enabled);

    // Deleting is not: it is the machine's own slot for that engine.
    let error = ts
        .service
        .delete_instance(&record.config.instance_id)
        .await
        .expect_err("native primary must be protected");
    assert!(
        matches!(error, ProviderServiceError::NativePrimaryProtected { .. }),
        "unexpected error: {error:?}"
    );
    assert!(
        ts.service
            .get_instance(&record.config.instance_id)
            .await
            .is_ok(),
        "the row must survive a refused delete"
    );
}

#[tokio::test]
async fn a_managed_instance_is_deletable() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(
            config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay),
            None,
        )
        .await
        .expect("create");
    ts.service
        .delete_instance(&record.config.instance_id)
        .await
        .expect("delete");
    assert!(ts.service.list_instances().await.expect("list").is_empty());
}

#[tokio::test]
async fn an_isolated_data_instance_registers_and_unregisters_its_stream() {
    let port = Arc::new(RecordingPort::default());
    let ts = TestService::with_managed_stream_port(port.clone()).await;

    let record = ts
        .service
        .create_instance(
            config(
                "opencode-work",
                DriverKind::OpenCode,
                StorageLayout::IsolatedData,
            ),
            None,
        )
        .await
        .expect("create");

    {
        let registered = port.registered.lock().expect("lock");
        assert_eq!(registered.len(), 1);
        assert_eq!(registered[0].instance_id, record.config.instance_id);
        assert_eq!(
            registered[0].location,
            "@local-data/provider-accounts/opencode/opencode-work/data"
        );
    }

    ts.service
        .delete_instance(&record.config.instance_id)
        .await
        .expect("delete");
    assert_eq!(port.unregistered.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn an_auth_overlay_instance_never_touches_the_managed_stream_port() {
    let port = Arc::new(RecordingPort::default());
    let ts = TestService::with_managed_stream_port(port.clone()).await;

    ts.service
        .create_instance(
            config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay),
            None,
        )
        .await
        .expect("create");

    assert!(
        port.registered.lock().expect("lock").is_empty(),
        "only isolated-data instances own a managed data root"
    );
}

#[tokio::test]
async fn a_driver_can_own_only_one_native_primary_slot() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(
            config("codex", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("first native primary");

    let error = ts
        .service
        .create_instance(
            config("codex-alt", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect_err("a second native primary for the same engine must be refused");
    assert!(
        matches!(
            error,
            ProviderServiceError::NativePrimaryAlreadyExists { .. }
        ),
        "unexpected error: {error:?}"
    );
    assert_eq!(
        ts.service.list_instances().await.expect("list").len(),
        1,
        "the refused create must not leave a row behind"
    );

    // A different engine has its own slot.
    ts.service
        .create_instance(
            config("claude", DriverKind::Claude, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("a different driver owns its own native slot");
}

#[tokio::test]
async fn a_managed_instance_cannot_be_promoted_onto_an_occupied_native_slot() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(
            config("codex", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("native primary");
    let managed = ts
        .service
        .create_instance(
            config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay),
            None,
        )
        .await
        .expect("managed instance");

    let mut promoted = managed.config.clone();
    promoted.storage_layout = StorageLayout::NativePrimary;
    let error = ts
        .service
        .update_instance(promoted, None)
        .await
        .expect_err("promotion onto an occupied slot must be refused");
    assert!(
        matches!(
            error,
            ProviderServiceError::NativePrimaryAlreadyExists { .. }
        ),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn the_native_slot_holder_may_update_itself() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(
            config("codex", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("native primary");

    // The guard excludes the instance itself, so ordinary edits keep working.
    let mut edited = record.config.clone();
    edited.display_name = Some("Renamed".to_string());
    let updated = ts
        .service
        .update_instance(edited, None)
        .await
        .expect("self update must not trip the single-slot guard");
    assert_eq!(updated.config.display_name.as_deref(), Some("Renamed"));
    assert_eq!(updated.config.storage_layout, StorageLayout::NativePrimary);
}

#[tokio::test]
async fn the_four_account_asset_columns_round_trip() {
    let ts = TestService::new().await;
    let mut cfg = config("codex-work", DriverKind::Codex, StorageLayout::AuthOverlay);
    cfg.role_notes = Some("Research budget".to_string());
    cfg.gateway_template_id = Some("gw-openrouter".to_string());
    cfg.import_source = Some("codex:abc123".to_string());
    cfg.region = Some("international".to_string());

    let created = ts.service.create_instance(cfg, None).await.expect("create");
    let loaded = ts
        .service
        .get_instance(&created.config.instance_id)
        .await
        .expect("reload");

    assert_eq!(loaded.config.role_notes.as_deref(), Some("Research budget"));
    assert_eq!(
        loaded.config.gateway_template_id.as_deref(),
        Some("gw-openrouter")
    );
    assert_eq!(loaded.config.import_source.as_deref(), Some("codex:abc123"));
    assert_eq!(loaded.config.region.as_deref(), Some("international"));
}

#[tokio::test]
async fn updating_native_primary_to_another_storage_layout_is_refused() {
    let ts = TestService::new().await;
    let record = ts
        .service
        .create_instance(
            config("codex", DriverKind::Codex, StorageLayout::NativePrimary),
            None,
        )
        .await
        .expect("create");

    for demoted_layout in [StorageLayout::AuthOverlay, StorageLayout::IsolatedData] {
        let mut demoted = record.config.clone();
        demoted.storage_layout = demoted_layout;
        let error = ts
            .service
            .update_instance(demoted, None)
            .await
            .expect_err("demoting native_primary must be refused");
        assert!(
            matches!(error, ProviderServiceError::NativePrimaryProtected { .. }),
            "unexpected error for {demoted_layout:?}: {error:?}"
        );
    }

    let mut updated = record.config.clone();
    updated.display_name = Some("Native Kept".to_string());
    let kept = ts
        .service
        .update_instance(updated, None)
        .await
        .expect("updating non-layout fields on native_primary must still succeed");
    assert_eq!(kept.config.storage_layout, StorageLayout::NativePrimary);

    let delete_error = ts
        .service
        .delete_instance(&record.config.instance_id)
        .await
        .expect_err("native_primary must still refuse deletion");
    assert!(matches!(
        delete_error,
        ProviderServiceError::NativePrimaryProtected { .. }
    ));
}
