//! Pure-JS zero-build conversation adapter scaffold generator (ADR-0030).
//!
//! Only generates readable `embedded_js` `driver` or `wrapper` plugins.
//! Legacy Python/Bash/Executable/`stdio-ndjson-v1`/`new URL(...)` templates are retired.

use crate::adapters::runner::io_utils::resolve_command_path;
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntime,
    ConversationAdapterRuntimeKind, ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult,
    EXTERNAL_ADAPTER_PROTOCOL_VERSION,
};
use crate::model::ConversationSourceKind;
use asset_core::contracts::{InfraError, InfraResult};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

use super::external_manifest::{
    ensure_not_wrapper_stream_adapter_id, is_valid_driver_id, validate_adapter_entry_path,
    RESERVED_WRAPPER_ADAPTER_IDS,
};

const SCAFFOLD_MIN_CORE_VERSION: &str = "0.7.0";
const RAW_SESSION_SCHEMA_VERSION: u32 = 1;

pub fn scaffold_external_adapter(
    params: ExternalAdapterScaffoldParams,
) -> InfraResult<ExternalAdapterScaffoldResult> {
    let plugin_kind = resolve_plugin_kind(&params)?;
    let id = params.id.trim().to_string();
    if !is_valid_driver_id(&id) {
        return Err(InfraError::Validation(format!(
            "invalid adapter id {id:?}: use lowercase ASCII letters, digits, '-', '_', or '.'"
        )));
    }
    let name = params.name.trim().to_string();
    if name.is_empty() {
        return Err(InfraError::Validation(
            "adapter name must not be empty".to_string(),
        ));
    }

    let wraps = validate_scaffold_target_and_wraps(plugin_kind, &id, &params.wraps)?;
    let runtime = scaffold_adapter_runtime(plugin_kind, &params)?;

    let target_dir = asset_core::host::path_utils::expand_path(&params.directory)?;
    let manifest_path = target_dir.join("conversation-adapter.json");
    let package_manifest_path = target_dir.join("conversation-adapter-package.json");
    let sample_fixture_name = match plugin_kind {
        ConversationAdapterPluginKind::Wrapper => "sample-wrapper.json",
        _ => "sample-session.json",
    };
    let request_fixture_path = target_dir.join("fixtures").join(sample_fixture_name);
    let response_fixture_path = target_dir
        .join("fixtures")
        .join("expected-card-contract.json");
    let entry_path = resolve_command_path(&target_dir, &runtime.entry);

    if params.dry_run {
        return Ok(ExternalAdapterScaffoldResult {
            dry_run: true,
            manifest_path: manifest_path.to_string_lossy().to_string(),
            request_fixture_path: request_fixture_path.to_string_lossy().to_string(),
            response_fixture_path: response_fixture_path.to_string_lossy().to_string(),
            export_request_fixture_path: package_manifest_path.to_string_lossy().to_string(),
            export_response_fixture_path: entry_path.to_string_lossy().to_string(),
        });
    }

    fs::create_dir_all(target_dir.join("fixtures")).map_err(InfraError::external)?;
    if let Some(parent) = entry_path.parent() {
        fs::create_dir_all(parent).map_err(InfraError::external)?;
    }

    write_if_missing(
        &entry_path,
        &render_entrypoint_template(plugin_kind, &id, &name),
    )?;
    if plugin_kind == ConversationAdapterPluginKind::Driver {
        write_scaffold_protocol_profile(&target_dir, &entry_path, &id)?;
    }

    let input_kinds = match plugin_kind {
        ConversationAdapterPluginKind::Wrapper => vec![
            ConversationSourceKind::Directory,
            ConversationSourceKind::File,
            ConversationSourceKind::Sqlite,
        ],
        _ => vec![
            ConversationSourceKind::Directory,
            ConversationSourceKind::File,
        ],
    };

    let manifest = ConversationAdapterManifest {
        schema_version: 1,
        id: id.clone(),
        name: name.clone(),
        version: "0.1.0".to_string(),
        protocol_version: EXTERNAL_ADAPTER_PROTOCOL_VERSION,
        command: Vec::new(),
        runtime: Some(runtime),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
        ],
        input_kinds,
        card_contract_version: Some(1),
        projection_version: Some(1),
        app_kind: None,
        card_kinds: Vec::new(),
        target_domains: Vec::new(),
        site_url: None,
        kind: Some(plugin_kind),
        wraps,
        raw_session_schema: Some(RAW_SESSION_SCHEMA_VERSION),
    };
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).map_err(InfraError::external)?,
    )
    .map_err(InfraError::external)?;

    let package_manifest = json!({
        "schema_version": 1,
        "package_id": format!("com.local.{id}"),
        "adapter_id": id,
        "name": name,
        "version": "0.1.0",
        "min_core_version": SCAFFOLD_MIN_CORE_VERSION,
        "record_kind": "session",
        "adapter_manifest": "conversation-adapter.json",
        "capabilities": ["probe", "list_sessions", "read_session"],
        "runtime": { "protocol": "embedded-js" },
        "changelog": []
    });
    fs::write(
        &package_manifest_path,
        serde_json::to_string_pretty(&package_manifest).map_err(InfraError::external)?,
    )
    .map_err(InfraError::external)?;

    match plugin_kind {
        ConversationAdapterPluginKind::Wrapper => {
            write_if_missing(
                &request_fixture_path,
                &serde_json::to_string_pretty(&json!({
                    "claimed_native_ids": [],
                    "threads": []
                }))
                .map_err(InfraError::external)?,
            )?;
            write_if_missing(
                &response_fixture_path,
                &serde_json::to_string_pretty(&json!({
                    "schema_version": 1,
                    "kind": "wrapper",
                    "note": "Wrappers claim native session IDs and delegate raw extraction to target drivers; they never own independent session attribution."
                }))
                .map_err(InfraError::external)?,
            )?;
        }
        _ => {
            write_if_missing(
                &request_fixture_path,
                &serde_json::to_string_pretty(&json!({
                    "external_id": format!("{id}-sample-1"),
                    "title": format!("{name} sample session"),
                    "project_path": null,
                    "started_at": "2026-01-01T00:00:00Z",
                    "updated_at": "2026-01-01T00:00:05Z",
                    "source_fingerprint": format!("{id}:sample:v1"),
                    "turns": [
                        {
                            "external_id": "turn-1",
                            "turn_index": 0,
                            "user_text": "Hello from fixture",
                            "title": null,
                            "started_at": "2026-01-01T00:00:00Z",
                            "ended_at": "2026-01-01T00:00:05Z",
                            "parts": [
                                {
                                    "role": "assistant",
                                    "kind": "text",
                                    "text": "Sample answer parsed by embedded JS driver.",
                                    "language": null,
                                    "command": null,
                                    "cwd": null,
                                    "status": null,
                                    "exit_code": null,
                                    "content_card": {
                                        "schema_version": 1,
                                        "kind": format!("{id}.answer"),
                                        "semantic_role": "answer",
                                        "renderer": "markdown"
                                    },
                                    "metadata_json": "{\"is_final_answer\":true}"
                                }
                            ]
                        }
                    ]
                }))
                .map_err(InfraError::external)?,
            )?;
            write_if_missing(
                &response_fixture_path,
                &serde_json::to_string_pretty(&json!({
                    "raw_session_schema": 1,
                    "card_contract_version": 1,
                    "allowed_renderers": [
                        "markdown",
                        "plain",
                        "path",
                        "json",
                        "code",
                        "command",
                        "terminal_output",
                        "diff",
                        "compact_action",
                        "subagent_tree",
                        "accordion"
                    ],
                    "allowed_icon_hints": [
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
                        "skill"
                    ]
                }))
                .map_err(InfraError::external)?,
            )?;
        }
    }

    Ok(ExternalAdapterScaffoldResult {
        dry_run: false,
        manifest_path: manifest_path.to_string_lossy().to_string(),
        request_fixture_path: request_fixture_path.to_string_lossy().to_string(),
        response_fixture_path: response_fixture_path.to_string_lossy().to_string(),
        export_request_fixture_path: package_manifest_path.to_string_lossy().to_string(),
        export_response_fixture_path: entry_path.to_string_lossy().to_string(),
    })
}

fn resolve_plugin_kind(
    params: &ExternalAdapterScaffoldParams,
) -> InfraResult<ConversationAdapterPluginKind> {
    match params.kind.unwrap_or(ConversationAdapterPluginKind::Driver) {
        ConversationAdapterPluginKind::Driver => Ok(ConversationAdapterPluginKind::Driver),
        ConversationAdapterPluginKind::Wrapper => Ok(ConversationAdapterPluginKind::Wrapper),
        ConversationAdapterPluginKind::CleaningCore => Err(InfraError::Validation(
            "scaffold only supports --kind driver or --kind wrapper".to_string(),
        )),
    }
}

fn validate_scaffold_target_and_wraps(
    plugin_kind: ConversationAdapterPluginKind,
    id: &str,
    raw_wraps: &[String],
) -> InfraResult<Vec<String>> {
    match plugin_kind {
        ConversationAdapterPluginKind::Driver => {
            ensure_not_wrapper_stream_adapter_id(id)?;
            if !raw_wraps.is_empty() {
                return Err(InfraError::Validation(
                    "--wraps is only valid when --kind wrapper".to_string(),
                ));
            }
            Ok(Vec::new())
        }
        ConversationAdapterPluginKind::Wrapper => {
            if raw_wraps.is_empty() {
                return Err(InfraError::Validation(
                    "wrapper scaffold requires at least one target driver via --wraps <driver-id>"
                        .to_string(),
                ));
            }
            let mut out = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for item in raw_wraps {
                let target = item.trim();
                if !is_valid_driver_id(target) {
                    return Err(InfraError::Validation(format!(
                        "invalid target driver id in --wraps: {item:?}"
                    )));
                }
                if target == id {
                    return Err(InfraError::Validation(format!(
                        "wrapper plugin {id} must not wrap itself"
                    )));
                }
                if RESERVED_WRAPPER_ADAPTER_IDS.contains(&target.to_ascii_lowercase().as_str()) {
                    return Err(InfraError::Validation(format!(
                        "wrapper plugin {id} must not target reserved wrapper id: {target}"
                    )));
                }
                if seen.insert(target.to_string()) {
                    out.push(target.to_string());
                }
            }
            Ok(out)
        }
        ConversationAdapterPluginKind::CleaningCore => Err(InfraError::Validation(
            "scaffold only supports --kind driver or --kind wrapper".to_string(),
        )),
    }
}

fn scaffold_adapter_runtime(
    plugin_kind: ConversationAdapterPluginKind,
    params: &ExternalAdapterScaffoldParams,
) -> InfraResult<ConversationAdapterRuntime> {
    if let Some(kind) = params.runtime_type.as_ref() {
        if *kind != ConversationAdapterRuntimeKind::EmbeddedJs {
            return Err(InfraError::Validation(format!(
                "only embedded_js runtime is supported (got {kind:?}); Python/Bash/Node/Executable scaffolds are retired"
            )));
        }
    }
    let default_entry = match plugin_kind {
        ConversationAdapterPluginKind::Wrapper => "wrapper.mjs",
        _ => "driver.mjs",
    };
    let entry = match params.runtime_entry.as_deref() {
        Some(raw) if raw.trim().is_empty() => {
            return Err(InfraError::Validation(
                "adapter runtime entry must not be empty".to_string(),
            ));
        }
        Some(raw) => raw.trim().to_string(),
        None => default_entry.to_string(),
    };
    validate_adapter_entry_path("adapter runtime entry", &entry)?;
    Ok(ConversationAdapterRuntime {
        kind: ConversationAdapterRuntimeKind::EmbeddedJs,
        entry,
        args: Vec::new(),
        version: None,
    })
}

fn write_if_missing(path: &Path, content: &str) -> InfraResult<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(InfraError::external)?;
    }
    fs::write(path, content).map_err(InfraError::external)
}

fn write_scaffold_protocol_profile(
    target_dir: &Path,
    entry_path: &Path,
    adapter_id: &str,
) -> InfraResult<()> {
    let profile_dir = entry_path.parent().unwrap_or(target_dir);
    let profile_path: PathBuf = profile_dir.join("protocol-profile.json");
    if profile_path.exists() {
        return Ok(());
    }
    fs::create_dir_all(profile_dir).map_err(InfraError::external)?;
    let host_json = serde_json::to_string(adapter_id).map_err(InfraError::external)?;
    let content = PROTOCOL_PROFILE_TEMPLATE.replace("\"example-host\"", &host_json);
    fs::write(&profile_path, content).map_err(InfraError::external)
}

fn render_entrypoint_template(
    plugin_kind: ConversationAdapterPluginKind,
    id: &str,
    name: &str,
) -> String {
    match plugin_kind {
        ConversationAdapterPluginKind::Wrapper => WRAPPER_STARTER
            .replace("__ADAPTER_ID__", id)
            .replace("__ADAPTER_NAME__", name),
        _ => DRIVER_STARTER
            .replace("__ADAPTER_ID__", id)
            .replace("__ADAPTER_NAME__", name),
    }
}

const PROTOCOL_PROFILE_TEMPLATE: &str = r##"{
  "schema_version": 1,
  "host": "example-host",
  "wireRules": [
    {
      "match": { "role": "developer" },
      "plane": "harness",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    }
  ],
  "envelopeTags": ["environment_context"],
  "systemTags": ["task-notification", "subagent_notification"],
  "requestTags": ["user_request"],
  "markdownSectionHeaders": ["agents.md"],
  "htmlCommentMarkers": [],
  "bracketMarkers": ["Request interrupted by user"],
  "unclosedWrapperTags": ["environment_context"],
  "tagDispositions": {
    "task-notification": {
      "plane": "agent_tool",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    },
    "subagent_notification": {
      "plane": "subagent",
      "whenIdle": "OpenSystemTurn",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "OpenSystemTurn"
    }
  }
}
"##;

const DRIVER_STARTER: &str = r##"/**
 * @file Pure-source embedded JS driver for __ADAPTER_NAME__ (__ADAPTER_ID__).
 *
 * ADR-0030 contract:
 * - Zero Node built-in imports, zero `cleaning/` imports, zero cross-driver imports.
 * - All I/O goes through the Rust-injected `host` capability object:
 *   `host.fs`, `host.sqlite`, `host.proto`, `host.sha256`, `host.path`,
 *   `host.progress`, `host.warn`.
 * - Verify offline with:
 *   `aiwc conversation adapter test <plugin_dir> --source ./fixtures/sample-session.json --json`
 */

const ADAPTER_ID = "__ADAPTER_ID__";

function resolveSourceFiles(host, source) {
  const location = typeof source?.location === "string" ? source.location.trim() : "";
  if (!location) return [];
  const info = host.fs.stat(location);
  if (!info || !info.exists) return [];
  if (info.isFile) return [location];
  if (info.isDir) {
    return host.fs
      .listDir(location)
      .filter((entry) => entry.isFile && entry.name.endsWith(".json"))
      .map((entry) => entry.path);
  }
  return [];
}

function loadRawSessionsFromFile(host, filePath) {
  const raw = host.fs.readText(filePath);
  const parsed = JSON.parse(raw);
  const items = Array.isArray(parsed?.sessions)
    ? parsed.sessions
    : parsed && typeof parsed === "object" && typeof parsed.external_id === "string"
      ? [parsed]
      : [];
  return items.map((session) => ({
    ...session,
    source_locator: session.source_locator ?? host.path.toPortable(filePath),
    source_fingerprint:
      session.source_fingerprint ?? `${ADAPTER_ID}:${host.sha256(raw).slice(0, 16)}`,
  }));
}

function loadAllSessions(host, source) {
  const out = [];
  for (const filePath of resolveSourceFiles(host, source)) {
    out.push(...loadRawSessionsFromFile(host, filePath));
  }
  return out;
}

/**
 * Optional driver-specific normalization hook executed before shared `cleaning/pipeline.mjs`.
 * Use this for agent-specific card convergence without modifying shared cleaning code.
 */
export function beforeClean(session, _ctx) {
  return session;
}

/**
 * Optional driver-specific post-processing hook executed after shared `cleaning/pipeline.mjs`.
 */
export function afterClean(session, _ctx) {
  return session;
}

export function probe(host, context) {
  const sessions = loadAllSessions(host, context?.source ?? null);
  return { session_count: sessions.length };
}

export function listSessions(host, source, _context) {
  const sessions = loadAllSessions(host, source);
  const descriptors = sessions.map((session) => ({
    external_id: session.external_id,
    updated_at: session.updated_at ?? null,
    source_locator: session.source_locator ?? null,
    version_token: session.source_fingerprint ?? `${ADAPTER_ID}:v1`,
  }));
  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, _context) {
  const requestedId =
    typeof params?.session_id === "string" && params.session_id.trim()
      ? params.session_id.trim()
      : null;
  const skipIds = new Set(
    Array.isArray(params?.claimed_native_ids)
      ? params.claimed_native_ids.filter((id) => typeof id === "string" && id.trim())
      : [],
  );
  const sessions = loadAllSessions(host, source).filter((session) => {
    if (skipIds.has(session.external_id)) return false;
    if (requestedId && session.external_id !== requestedId) return false;
    return true;
  });
  return {
    sessions,
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}
"##;

const WRAPPER_STARTER: &str = r##"/**
 * @file Pure-source embedded JS ADE wrapper for __ADAPTER_NAME__ (__ADAPTER_ID__).
 *
 * ADR-0030 contract:
 * - Zero Node built-in imports, zero `cleaning/` imports, zero direct driver imports.
 * - Wrappers NEVER own independent session attribution; sessions remain owned by
 *   their underlying native driver ID declared in `wraps`.
 * - Verify offline with:
 *   `aiwc conversation adapter test <plugin_dir> --source ./fixtures/sample-wrapper.json --json`
 */

function readWrapperFixture(host, source) {
  const location = typeof source?.location === "string" ? source.location.trim() : "";
  if (!location) return null;
  const info = host.fs.stat(location);
  if (!info || !info.exists || !info.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(location));
  } catch (err) {
    host.warn(`failed reading wrapper source: ${String(err)}`);
    return null;
  }
}

export function probe(host, context) {
  const fixture = readWrapperFixture(host, context?.source ?? null);
  const threadCount = Array.isArray(fixture?.threads) ? fixture.threads.length : 0;
  return { thread_count: threadCount };
}

/**
 * Return native session IDs claimed by this wrapper so native drivers skip duplicates.
 */
export function collectClaimedNativeIds(host, _targetDriverId, source) {
  const fixture = readWrapperFixture(host, source);
  if (!Array.isArray(fixture?.claimed_native_ids)) return [];
  return fixture.claimed_native_ids.filter(
    (id) => typeof id === "string" && id.trim().length > 0,
  );
}

export function listSessions(_host, _source, _context) {
  return {
    descriptors: [],
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(_host, _source, _params, _context) {
  return {
    sessions: [],
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}
"##;
