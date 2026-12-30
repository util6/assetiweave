use std::{collections::HashSet, path::Path};

use super::adapter::{AccountImportAdapter, AccountImportRegistry, AccountImportRoot};
use super::adapters::default_registry;
use super::matching::{
    classify_existing, cross_source_conflict, dedupe_candidates, find_existing_by_identity,
    same_driver_and_account,
};
use super::types::{
    AccountImportDiscovery, AccountImportItemStatus, AccountImportPreview, AccountImportPreviewItem,
};
use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError, paths::PathAnchors};

/// Stateless discovery and classification for external account stores.
#[derive(Clone, Debug)]
pub struct AccountImportService {
    anchors: PathAnchors,
}

impl AccountImportService {
    /// Builds a service that folds discovered absolute paths through `anchors`.
    pub fn new(anchors: PathAnchors) -> Self {
        Self { anchors }
    }

    /// The registry this service discovers through.
    pub fn registry(&self) -> AccountImportRegistry {
        default_registry()
    }

    /// Resolves one adapter by id, or `None` when this build registers no such source.
    pub fn adapter(&self, adapter_id: &str) -> Option<std::sync::Arc<dyn AccountImportAdapter>> {
        self.registry().get(adapter_id)
    }

    /// Probes one adapter's local data root.
    pub fn probe(
        &self,
        adapter_id: &str,
        explicit: Option<&Path>,
    ) -> Result<AccountImportRoot, ProviderServiceError> {
        let adapter = self.require_adapter(adapter_id)?;
        Ok(adapter.probe_root(&self.anchors.home, explicit))
    }

    /// Discovers every candidate one adapter can see.
    ///
    /// Discovery is strictly read-only: a missing or unreadable source directory yields no
    /// candidates rather than an error, because an import preview must work on a machine
    /// where only some of the stores exist.
    pub fn discover(
        &self,
        adapter_id: &str,
        root: &AccountImportRoot,
    ) -> Result<AccountImportDiscovery, ProviderServiceError> {
        let adapter = self.require_adapter(adapter_id)?;
        let mut discovery = adapter.discover(root, &self.anchors)?;
        discovery.candidates = dedupe_candidates(discovery.candidates);
        Ok(discovery)
    }

    fn require_adapter(
        &self,
        adapter_id: &str,
    ) -> Result<std::sync::Arc<dyn AccountImportAdapter>, ProviderServiceError> {
        self.adapter(adapter_id).ok_or_else(|| {
            ProviderServiceError::invalid(format!("unknown import adapter '{adapter_id}'"))
        })
    }

    /// Classifies discovered candidates against the instances already in the control plane.
    ///
    /// The anchor is **engine + credential fingerprint**, so a candidate only ever meets an
    /// existing row that is genuinely the same account. When it does, the adapter namespace
    /// recorded on that row decides between a plain refresh and a cross-source conflict.
    pub fn preview(
        &self,
        discovery: AccountImportDiscovery,
        existing: &[ProviderInstanceRecord],
    ) -> AccountImportPreview {
        let mut preview = AccountImportPreview {
            unreadable: discovery.unreadable,
            ..AccountImportPreview::default()
        };
        let mut seen_ids: HashSet<String> = HashSet::new();
        for candidate in discovery.candidates {
            let id = candidate.instance_id.clone();
            let id_text = id.to_string();
            let existing_by_id = existing
                .iter()
                .find(|record| record.config.instance_id == id);
            let existing_by_identity = find_existing_by_identity(existing, &candidate);

            let (status, message) = if let Some(record) = existing_by_identity {
                if let Some(conflict) = cross_source_conflict(record, &candidate) {
                    conflict
                } else {
                    classify_existing(
                        record,
                        &candidate,
                        "same engine and credential already imported as '{}'",
                        record.config.instance_id.as_str(),
                    )
                }
            } else if let Some(record) = existing_by_id {
                if same_driver_and_account(record, &candidate) {
                    if let Some(conflict) = cross_source_conflict(record, &candidate) {
                        conflict
                    } else {
                        classify_existing(
                            record,
                            &candidate,
                            "instance id '{}' is already imported",
                            id_text.as_str(),
                        )
                    }
                } else {
                    (
                        AccountImportItemStatus::Conflict,
                        Some(format!(
                            "instance id '{}' already belongs to driver '{}'",
                            record.config.instance_id, record.config.driver
                        )),
                    )
                }
            } else if seen_ids.contains(&id_text) {
                (
                    AccountImportItemStatus::Conflict,
                    Some("duplicate instance id across import sources".to_string()),
                )
            } else {
                (AccountImportItemStatus::New, None)
            };
            seen_ids.insert(id_text);

            match status {
                AccountImportItemStatus::New => preview.new_count += 1,
                AccountImportItemStatus::Refreshable => preview.refreshable_count += 1,
                AccountImportItemStatus::AlreadyUpToDate => preview.already_up_to_date_count += 1,
                AccountImportItemStatus::Conflict => preview.conflict_count += 1,
            }
            preview.items.push(AccountImportPreviewItem {
                instance_id: id,
                driver: candidate.driver,
                source_kind: candidate.source_kind,
                display_name: candidate.display_name,
                account_identifier: candidate.account_identifier,
                region: candidate.region,
                plan_label: candidate.plan_label,
                source: candidate.source,
                status,
                message,
            });
        }
        preview
    }
}
