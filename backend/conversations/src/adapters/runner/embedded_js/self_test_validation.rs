//! Report types, manifest/package validators, and card-contract checks for embedded JS self-test.

use crate::adapters::runner::external_manifest::{
    is_valid_driver_id, validate_adapter_entry_path, validate_manifest_shape,
};
use crate::adapters::runner::package::{
    ConversationAdapterPackageManifest, ConversationAdapterPackageRuntimeProtocol,
};
use crate::adapters::runner::types::{ConversationAdapterManifest, ConversationAdapterRuntimeKind};
use crate::model::projection::{validate_normalized_content_card, ProjectionError};
use crate::model::NormalizedConversationSession;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Controlled frontend `icon_hint` pool synchronized with
/// `frontend/src/components/conversations/ConversationCardKindRegistry.tsx`.
pub const ALLOWED_ICON_HINTS: &[&str] = &[
    "brain",
    "book-open",
    "code",
    "command",
    "result",
    "terminal",
    "tool",
    "subagent",
    "subagent-tree",
    "subagent_tree",
    "accordion",
    "diff",
    "eye",
    "file-change",
    "skill",
];

#[derive(Debug, Clone)]
pub struct AdapterSelfTestParams {
    pub plugin_dir: PathBuf,
    pub source: Option<PathBuf>,
    pub session_id: Option<String>,
    pub cleaning_dir: Option<PathBuf>,
    pub timeout: Option<Duration>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterSelfTestDiagnostic {
    pub ok: bool,
    pub stage: String,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<JsonValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterSelfTestReport {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub plugin_dir: String,
    pub stage: String,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    pub warnings: Vec<String>,
    pub stages_passed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe: Option<JsonValue>,
    pub session_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested_session_id: Option<String>,
    pub turn_count: usize,
    pub part_count: usize,
    pub card_kinds_seen: Vec<String>,
    pub diagnostics: Vec<AdapterSelfTestDiagnostic>,
}

pub(super) struct ReportBuilder {
    pub(super) plugin_dir: String,
    pub(super) adapter_id: Option<String>,
    pub(super) kind: Option<String>,
    pub(super) warnings: Vec<String>,
    pub(super) stages_passed: Vec<String>,
    pub(super) probe: Option<JsonValue>,
    pub(super) session_count: usize,
    pub(super) tested_session_id: Option<String>,
    pub(super) turn_count: usize,
    pub(super) part_count: usize,
    pub(super) card_kinds_seen: Vec<String>,
    pub(super) diagnostics: Vec<AdapterSelfTestDiagnostic>,
}

impl ReportBuilder {
    pub(super) fn new(plugin_dir: &Path) -> Self {
        Self {
            plugin_dir: plugin_dir.to_string_lossy().to_string(),
            adapter_id: None,
            kind: None,
            warnings: Vec::new(),
            stages_passed: Vec::new(),
            probe: None,
            session_count: 0,
            tested_session_id: None,
            turn_count: 0,
            part_count: 0,
            card_kinds_seen: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    pub(super) fn pass_stage(&mut self, stage: &str, message: impl Into<String>) {
        self.stages_passed.push(stage.to_string());
        self.diagnostics.push(AdapterSelfTestDiagnostic {
            ok: true,
            stage: stage.to_string(),
            code: "OK".to_string(),
            message: message.into(),
            file_hint: None,
            suggestion: None,
            details: None,
        });
    }

    pub(super) fn fail(
        mut self,
        stage: &str,
        code: &str,
        message: impl Into<String>,
        file_hint: Option<String>,
        suggestion: Option<String>,
        stack: Option<String>,
    ) -> AdapterSelfTestReport {
        let msg = message.into();
        self.diagnostics.push(AdapterSelfTestDiagnostic {
            ok: false,
            stage: stage.to_string(),
            code: code.to_string(),
            message: msg.clone(),
            file_hint: file_hint.clone(),
            suggestion: suggestion.clone(),
            details: stack.as_ref().map(|s| json!({ "stack": s })),
        });
        AdapterSelfTestReport {
            ok: false,
            adapter_id: self.adapter_id,
            kind: self.kind,
            plugin_dir: self.plugin_dir,
            stage: stage.to_string(),
            code: code.to_string(),
            message: msg,
            file_hint,
            suggestion,
            stack,
            warnings: self.warnings,
            stages_passed: self.stages_passed,
            probe: self.probe,
            session_count: self.session_count,
            tested_session_id: self.tested_session_id,
            turn_count: self.turn_count,
            part_count: self.part_count,
            card_kinds_seen: self.card_kinds_seen,
            diagnostics: self.diagnostics,
        }
    }

    pub(super) fn finish_ok(self, message: impl Into<String>) -> AdapterSelfTestReport {
        AdapterSelfTestReport {
            ok: true,
            adapter_id: self.adapter_id,
            kind: self.kind,
            plugin_dir: self.plugin_dir,
            stage: "complete".to_string(),
            code: "OK".to_string(),
            message: message.into(),
            file_hint: None,
            suggestion: None,
            stack: None,
            warnings: self.warnings,
            stages_passed: self.stages_passed,
            probe: self.probe,
            session_count: self.session_count,
            tested_session_id: self.tested_session_id,
            turn_count: self.turn_count,
            part_count: self.part_count,
            card_kinds_seen: self.card_kinds_seen,
            diagnostics: self.diagnostics,
        }
    }
}

pub(super) fn validate_manifest_for_self_test(
    manifest: &ConversationAdapterManifest,
) -> Result<(), (&'static str, String, String)> {
    if manifest.id.trim().is_empty() || !is_valid_driver_id(&manifest.id) {
        return Err((
            "MISSING_FIELD",
            format!("invalid or missing adapter id: {:?}", manifest.id),
            "set 'id' to lowercase ASCII letters, digits, '-', '_', or '.'".to_string(),
        ));
    }
    if manifest.name.trim().is_empty() {
        return Err((
            "MISSING_FIELD",
            "adapter 'name' is required".to_string(),
            "set a non-empty 'name' in conversation-adapter.json".to_string(),
        ));
    }
    match manifest.runtime.as_ref() {
        Some(rt) if rt.kind == ConversationAdapterRuntimeKind::EmbeddedJs => {
            if let Err(err) = validate_adapter_entry_path("runtime.entry", &rt.entry) {
                return Err((
                    "INVALID_ENTRY",
                    err.to_string(),
                    "use a relative path inside the plugin directory".to_string(),
                ));
            }
        }
        Some(rt) => {
            return Err((
                "UNSUPPORTED_RUNTIME",
                format!(
                    "only embedded_js runtime is supported by self-test (got {:?})",
                    rt.kind
                ),
                "switch runtime.type to 'embedded_js' and migrate entrypoint to host.* API"
                    .to_string(),
            ));
        }
        None => {
            return Err((
                "UNSUPPORTED_RUNTIME",
                "manifest must declare runtime.type = 'embedded_js' (legacy command arrays are retired)".to_string(),
                "add \"runtime\": { \"type\": \"embedded_js\", \"entry\": \"driver.mjs\" }".to_string(),
            ));
        }
    }

    for card_kind in &manifest.card_kinds {
        if let Some(icon) = card_kind.icon_hint.as_deref() {
            if !ALLOWED_ICON_HINTS.contains(&icon.trim()) {
                return Err((
                    "INVALID_ICON_HINT",
                    format!(
                        "card_kind '{}' declares unsupported icon_hint {:?}",
                        card_kind.id, icon
                    ),
                    format!(
                        "choose one of the controlled icon_hint values: {}",
                        ALLOWED_ICON_HINTS.join(", ")
                    ),
                ));
            }
        }
    }

    if let Err(err) = validate_manifest_shape(manifest) {
        let msg = err.to_string();
        let code = if msg.contains("unsupported conversation card renderer")
            || msg.contains("default_renderer")
            || msg.contains("allowed_renderers")
            || msg.contains("allow at least one renderer")
        {
            "INVALID_RENDERER"
        } else if msg.contains("icon_hint") {
            "INVALID_ICON_HINT"
        } else if msg.contains("card kind") {
            "INVALID_CARD_KIND"
        } else {
            "INVALID_MANIFEST"
        };
        return Err((
            code,
            msg,
            "fix the reported field in conversation-adapter.json and re-run self-test".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn validate_package_for_self_test(
    pkg_path: &Path,
    manifest: &ConversationAdapterManifest,
) -> Result<(), (&'static str, String, String)> {
    let raw = fs::read_to_string(pkg_path).map_err(|err| {
        (
            "PACKAGE_READ_ERROR",
            err.to_string(),
            "check file permissions".to_string(),
        )
    })?;
    let pkg: ConversationAdapterPackageManifest = serde_json::from_str(&raw).map_err(|err| {
        let msg = err.to_string();
        let code = if msg.contains("missing field") {
            "MISSING_FIELD"
        } else {
            "INVALID_JSON"
        };
        (
            code,
            format!("invalid conversation-adapter-package.json: {msg}"),
            "fix conversation-adapter-package.json syntax and required fields".to_string(),
        )
    })?;
    if pkg.runtime.protocol != ConversationAdapterPackageRuntimeProtocol::EmbeddedJs {
        return Err((
            "UNSUPPORTED_RUNTIME",
            format!(
                "package runtime.protocol must be 'embedded-js' (got '{}')",
                pkg.runtime.protocol.as_str()
            ),
            "set runtime.protocol to 'embedded-js' in conversation-adapter-package.json"
                .to_string(),
        ));
    }
    if pkg.version != manifest.version {
        return Err((
            "VERSION_MISMATCH",
            format!(
                "package version '{}' differs from manifest version '{}'",
                pkg.version, manifest.version
            ),
            "keep 'version' identical in both conversation-adapter-package.json and conversation-adapter.json".to_string(),
        ));
    }
    if let Some(adapter_id) = pkg.adapter_id.as_deref() {
        if adapter_id != manifest.id {
            return Err((
                "ID_MISMATCH",
                format!(
                    "package adapter_id '{}' differs from manifest id '{}'",
                    adapter_id, manifest.id
                ),
                "keep adapter_id aligned with conversation-adapter.json 'id'".to_string(),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_cleaned_sessions(
    final_json: JsonValue,
    manifest: &ConversationAdapterManifest,
    runtime_entry: &str,
    report: &mut ReportBuilder,
) -> Result<(), (&'static str, String, String, String)> {
    let Some(sessions_arr) = final_json.as_array() else {
        return Err((
            "INVALID_SESSION_SHAPE",
            "cleaned output must be an array of sessions".to_string(),
            runtime_entry.to_string(),
            "ensure beforeClean/afterClean return session objects".to_string(),
        ));
    };

    let mut card_kinds_seen = BTreeSet::new();
    let mut turn_count = 0usize;
    let mut part_count = 0usize;

    for (s_idx, raw_session) in sessions_arr.iter().enumerate() {
        let session: NormalizedConversationSession = serde_json::from_value(raw_session.clone())
            .map_err(|err| {
                let err_str = err.to_string();
                let code = if err_str.contains("missing field") {
                    "MISSING_FIELD"
                } else {
                    "INVALID_SESSION_SHAPE"
                };
                (
                    code,
                    format!(
                        "session[{s_idx}] failed NormalizedConversationSession decoding: {err_str}"
                    ),
                    runtime_entry.to_string(),
                    "ensure every session has external_id and turns[] with prompt/parts[]"
                        .to_string(),
                )
            })?;
        if session.external_id.trim().is_empty() {
            return Err((
                "MISSING_FIELD",
                format!("session[{s_idx}] is missing non-empty external_id"),
                runtime_entry.to_string(),
                "populate session.external_id in readSession()".to_string(),
            ));
        }
        for (t_idx, turn) in session.turns.iter().enumerate() {
            turn_count += 1;
            if turn.prompt.trim().is_empty() {
                return Err((
                    "MISSING_FIELD",
                    format!("session[{s_idx}].turns[{t_idx}] is missing non-empty prompt"),
                    runtime_entry.to_string(),
                    "populate turn.prompt (or turn.user_text) for every turn".to_string(),
                ));
            }
            for (p_idx, part) in turn.parts.iter().enumerate() {
                part_count += 1;
                if let Err(err) = validate_normalized_content_card(
                    part,
                    &manifest.id,
                    manifest.card_contract_version,
                    &manifest.card_kinds,
                ) {
                    let (code, file_hint, suggestion) = map_projection_error(&err, runtime_entry);
                    return Err((
                        code,
                        format!("session[{s_idx}].turns[{t_idx}].parts[{p_idx}]: {err}"),
                        file_hint,
                        suggestion,
                    ));
                }
                if let Some(card) = part.content_card.as_ref() {
                    card_kinds_seen.insert(card.kind.clone());
                }
            }
        }
    }

    report.session_count = sessions_arr.len();
    report.turn_count = turn_count;
    report.part_count = part_count;
    report.card_kinds_seen = card_kinds_seen.into_iter().collect();
    report.pass_stage(
        "card_validation",
        format!(
            "validated {} session(s), {} turn(s), {} part(s)",
            report.session_count, report.turn_count, report.part_count
        ),
    );
    Ok(())
}

fn map_projection_error(err: &ProjectionError, entry_rel: &str) -> (&'static str, String, String) {
    match err {
        ProjectionError::UnsupportedRenderer { .. } | ProjectionError::RendererNotAllowed { .. } => (
            "INVALID_RENDERER",
            entry_rel.to_string(),
            "use a controlled renderer from: markdown, plain, path, json, code, command, terminal_output, diff, compact_action, subagent_tree, accordion".to_string(),
        ),
        ProjectionError::MissingCardKind | ProjectionError::InvalidCardKind { .. } => (
            "INVALID_CARD_KIND",
            entry_rel.to_string(),
            "use '<adapter_id>.<card_name>' with lowercase ASCII letters, digits, dots, underscores, or hyphens".to_string(),
        ),
        ProjectionError::MissingContractVersion { .. } => (
            "MISSING_FIELD",
            "conversation-adapter.json".to_string(),
            "set \"card_contract_version\": 1 in conversation-adapter.json".to_string(),
        ),
        _ => (
            "CARD_CONTRACT_ERROR",
            entry_rel.to_string(),
            "align content_card descriptor with conversation-adapter.json card_kinds[]".to_string(),
        ),
    }
}
