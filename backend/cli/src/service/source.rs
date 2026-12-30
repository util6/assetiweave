use anyhow::{Context, Result};
use asset_service::skills::{
    AssetKind, Source, SourceAddParams, SourceInput, SourceKind, SourceRemoveParams,
    SourceScanParams,
};

use super::CliService;

impl CliService {
    pub async fn list_sources(&self) -> Result<Vec<Source>> {
        self.app_service
            .skills()
            .list_sources()
            .await
            .context("failed to list sources")
    }

    pub async fn add_source(
        &self,
        root_path: String,
        name: Option<String>,
        kind: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let default_kind = kind.and_then(|k| match k.to_lowercase().as_str() {
            "skill" => Some(AssetKind::Skill),
            "mcp" => Some(AssetKind::Mcp),
            "prompt" => Some(AssetKind::Prompt),
            "rule" => Some(AssetKind::Rule),
            _ => None,
        });

        let source_name = name.unwrap_or_else(|| {
            std::path::Path::new(&root_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Custom Source")
                .to_string()
        });

        let source = SourceInput {
            id: None,
            name: source_name,
            kind: SourceKind::Local,
            root_path,
            scanner_kind: None,
            source_origin: None,
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec![],
            exclude_globs: vec![],
            default_kind,
            enabled: true,
            priority: 0,
        };

        let params = SourceAddParams { source, dry_run };

        let result = self
            .app_service
            .skills()
            .add_source_with_options(params)
            .await
            .context("failed to add source")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn remove_source(
        &self,
        id: String,
        yes: bool,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = SourceRemoveParams { id, dry_run, yes };
        let result = self
            .app_service
            .skills()
            .remove_source(params)
            .await
            .context("failed to remove source")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn scan_sources(
        &self,
        kind: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let kind_enum = kind.and_then(|k| match k.to_lowercase().as_str() {
            "skill" => Some(AssetKind::Skill),
            "mcp" => Some(AssetKind::Mcp),
            "prompt" => Some(AssetKind::Prompt),
            "rule" => Some(AssetKind::Rule),
            _ => None,
        });

        let params = SourceScanParams {
            kind: kind_enum,
            dry_run,
        };
        let result = self
            .app_service
            .skills()
            .scan_sources(params)
            .await
            .context("failed to scan sources")?;
        Ok(serde_json::to_value(result)?)
    }
}
