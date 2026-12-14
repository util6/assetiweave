//! Adapter-boundary behaviour: registry composition, self-description and the default
//! read-only extension seams.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::DriverKind;

use super::*;
use crate::{error::ProviderServiceError, paths::PathAnchors};

/// An adapter that records nothing and reads nothing; it exists to prove the registry is
/// driven entirely by what an adapter declares about itself.
struct StubAdapter {
    id: &'static str,
    drivers: Vec<DriverKind>,
    root: Option<PathBuf>,
    quota: bool,
    totp: bool,
}

impl StubAdapter {
    fn new(id: &'static str, drivers: Vec<DriverKind>) -> Self {
        Self {
            id,
            drivers,
            root: None,
            quota: false,
            totp: false,
        }
    }

    fn detected(mut self, root: PathBuf) -> Self {
        self.root = Some(root);
        self
    }

    fn with_quota(mut self) -> Self {
        self.quota = true;
        self
    }

    fn with_totp(mut self) -> Self {
        self.totp = true;
        self
    }
}

impl AccountImportAdapter for StubAdapter {
    fn descriptor(&self) -> AccountImportAdapterDescriptor {
        AccountImportAdapterDescriptor {
            adapter_id: self.id,
            display_name: "Stub source",
            summary: "a source that reads nothing",
            supported_drivers: self.drivers.clone(),
            capabilities: AccountImportCapabilities {
                read_only: true,
                quota_observations: self.quota,
                totp_entries: self.totp,
            },
        }
    }

    fn probe_root(&self, _home: &Path, explicit: Option<&Path>) -> AccountImportRoot {
        let root = explicit
            .map(Path::to_path_buf)
            .or_else(|| self.root.clone());
        AccountImportRoot::new(
            root.clone(),
            root.map(|_| "stub".to_string()),
            "stub probe".into(),
        )
    }

    fn discover(
        &self,
        _root: &AccountImportRoot,
        _anchors: &PathAnchors,
    ) -> Result<AccountImportDiscovery, ProviderServiceError> {
        Ok(AccountImportDiscovery::default())
    }
}

fn registry(adapters: Vec<StubAdapter>) -> AccountImportRegistry {
    let mut registry = AccountImportRegistry::empty();
    for adapter in adapters {
        registry.register(Arc::new(adapter));
    }
    registry
}

#[test]
fn the_registry_lists_every_adapter_in_registration_order() {
    let registry = registry(vec![
        StubAdapter::new("first", vec![DriverKind::Codex]),
        StubAdapter::new("second", vec![DriverKind::Claude]),
    ]);

    let ids: Vec<&str> = registry
        .descriptors()
        .iter()
        .map(|descriptor| descriptor.adapter_id)
        .collect();
    assert_eq!(ids, vec!["first", "second"]);
    assert_eq!(registry.len(), 2);
    assert!(!registry.is_empty());
}

#[test]
fn an_adapter_is_found_by_the_id_it_declared_for_itself() {
    let registry = registry(vec![
        StubAdapter::new("alpha", vec![DriverKind::Codex]),
        StubAdapter::new("beta", vec![DriverKind::Claude]),
    ]);

    let found = registry.get("beta").expect("beta is registered");
    assert_eq!(found.descriptor().adapter_id, "beta");
    assert!(registry.get("missing").is_none());
}

#[test]
fn a_descriptor_declares_its_engines_and_read_only_guarantee() {
    let registry = registry(vec![StubAdapter::new(
        "alpha",
        vec![DriverKind::Codex, DriverKind::Claude],
    )]);

    let descriptor = &registry.descriptors()[0];
    assert_eq!(
        descriptor.supported_drivers,
        vec![DriverKind::Codex, DriverKind::Claude]
    );
    assert!(
        descriptor.capabilities.read_only,
        "an import source must never claim it may write"
    );
}

#[test]
fn an_adapter_with_no_opt_in_declares_neither_extension_seam() {
    let registry = registry(vec![StubAdapter::new("alpha", vec![DriverKind::Codex])]);
    let capabilities = registry.descriptors()[0].capabilities;

    assert!(!capabilities.quota_observations);
    assert!(!capabilities.totp_entries);
}

#[test]
fn the_quota_and_totp_seams_default_to_unsupported_without_breaking_discovery() {
    let dir = tempfile::tempdir().expect("temp dir");
    let registry = registry(vec![StubAdapter::new("alpha", vec![DriverKind::Codex])]);
    let adapter = registry.get("alpha").expect("registered");
    let root = adapter.probe_root(dir.path(), None);
    let anchors = crate::test_support::sandbox_anchors(dir.path());

    assert!(
        adapter
            .read_quota_observations(&root, &anchors)
            .expect("quota seam")
            .is_empty(),
        "an adapter that never opted in must return no quota observations, not an error"
    );
    assert!(
        adapter
            .discover_totp_entries(&root, &anchors)
            .expect("totp seam")
            .is_empty(),
        "an adapter that never opted in must return no TOTP entries, not an error"
    );
}

#[test]
fn an_adapter_that_opts_in_declares_the_seam_it_implements() {
    let registry = registry(vec![StubAdapter::new("alpha", vec![DriverKind::Codex])
        .with_quota()
        .with_totp()]);
    let capabilities = registry.descriptors()[0].capabilities;

    assert!(capabilities.quota_observations);
    assert!(capabilities.totp_entries);
}

#[test]
fn an_explicit_directory_wins_over_an_adapter_default_root() {
    let dir = tempfile::tempdir().expect("temp dir");
    let explicit = dir.path().join("chosen");
    std::fs::create_dir_all(&explicit).expect("dir");
    let fallback = dir.path().join("fallback");
    std::fs::create_dir_all(&fallback).expect("dir");

    let registry = registry(vec![
        StubAdapter::new("alpha", vec![DriverKind::Codex]).detected(fallback)
    ]);
    let adapter = registry.get("alpha").expect("registered");
    let root = adapter.probe_root(dir.path(), Some(&explicit));

    assert_eq!(root.root.as_deref(), Some(explicit.as_path()));
    assert!(root.detected());
}

#[test]
fn a_machine_without_the_store_reports_no_root_instead_of_failing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let registry = registry(vec![StubAdapter::new("alpha", vec![DriverKind::Codex])]);
    let adapter = registry.get("alpha").expect("registered");

    let root = adapter.probe_root(dir.path(), None);
    assert!(root.root.is_none());
    assert!(!root.detected());
}

#[test]
fn an_empty_registry_is_a_valid_registry() {
    let registry = AccountImportRegistry::empty();
    assert!(registry.is_empty());
    assert!(registry.descriptors().is_empty());
    assert!(registry.get("anything").is_none());
}

#[test]
fn adapter_private_probe_state_is_opaque_to_the_boundary() {
    let root = AccountImportRoot::new(None, None, "detail".to_string())
        .with_state(Box::new(String::from("vendor-specific")));
    assert_eq!(
        root.state::<String>().map(String::as_str),
        Some("vendor-specific")
    );
    assert!(root.state::<u32>().is_none());
    // The private slot must never surface as data in diagnostics.
    assert!(!format!("{root:?}").contains("vendor-specific"));
}

#[test]
fn a_totp_entry_never_prints_its_secret() {
    let entry = ExternalTotpEntry {
        account_identifier: Some("one@example.com".to_string()),
        issuer: Some("issuer".to_string()),
        label: Some("label".to_string()),
        secret: Some(serde_json::json!({"seed": "JBSWY3DPEHPK3PXP"})),
    };
    assert!(!format!("{entry:?}").contains("JBSWY3DPEHPK3PXP"));
}
