#![allow(clippy::disallowed_methods)]
//! Real-host acceptance gate for `pnpm providers:verify-live` (issue 388, upgraded by 408).
//!
//! Four phases, all against the real host:
//!
//! * **A · official CDN marketplace** — a live fetch of the official ACP registry that
//!   asserts a long-tail catalog (`>= 20` entries) and that every brand icon came from
//!   the trusted CDN host.
//! * **B · golden triangle handshake + capability truth** — `opencode` (ACP), `antigravity`
//!   (Homebrew `agy acp`) and `codex` (`app-server`) are probed through
//!   `ProviderService::probe_active` and must reach `Ready` with a non-empty dynamic model
//!   list. On top of that the *capability snapshot itself* is asserted: every engine must
//!   report a non-empty `probed_version` and a `Confirmed` probe state, `codex` / `opencode`
//!   must report `supports_ephemeral_session == true` (opencode specifically through
//!   `sessionCapabilities.delete`), and `antigravity` must honestly report `false` for the
//!   releases this gate has pinned as not advertising `delete`.
//! * **C · capability gating rejection** — a stateless one-shot aimed at `antigravity` must
//!   be refused by the execution port with `unsupported_capability` *before* any child
//!   process exists, and the business boundary must refuse to dispatch it at all.
//! * **D · single-environment business end-to-end + zero residue** — the *real* business
//!   entry points (`AiOrchestrationService::run_card_translation` / `run_prompt_optimization`)
//!   run through the #407 `translation.card` / `prompt.optimization` bindings on every
//!   admitted engine, and neither the managed scratch roots nor the host's **real** external
//!   session stores may gain anything attributable to this run.
//!
//! Non-destructive by construction: the whole run lives inside a throw-away
//! `ASSETIWEAVE_HOME` (`tempfile`), so the user's `~/.assetiweave/control_plane.sqlite`,
//! the business session database and the managed cache are never touched. Engine login
//! state (`~/.codex`, `~/.claude`, `~/.gemini`, `~/.config/opencode`) is deliberately
//! **not** redirected — a handshake without the host's real login state cannot succeed,
//! so `HOME` stays exactly as it is. Every external-store read in this file is strictly
//! read-only (SQLite is opened `SQLITE_OPEN_READ_ONLY`, rollout files are only read).
//!
//! CI never runs it: `#[ignore]` keeps it out of the default run and
//! `ASSETIWEAVE_PROVIDERS_LIVE_VERIFY=1` must be set explicitly.
//!
//! ```text
//! ASSETIWEAVE_PROVIDERS_LIVE_VERIFY=1 \
//!   CARGO_TARGET_DIR=... cargo test -p asset_service --test providers_live_verify \
//!   -- --ignored --nocapture
//! ```
//!
//! The structured summary is printed between `ASSETIWEAVE_VERIFY_REPORT_BEGIN` and
//! `ASSETIWEAVE_VERIFY_REPORT_END` so `scripts/verify-providers-live.mjs` can render the
//! human-readable report and aggregate the exit code.

#![cfg(all(unix, not(target_os = "windows")))]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use agent_contracts::{
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionPort, AgentExecutionPortError,
    AgentExecutionPurpose, AgentExecutionRequest, AgentExecutionTarget, AiBusinessSlot,
    CapabilityProbeState, ExecutionCancellation, ProviderHealthState, ProviderInstanceId,
    ProviderStatusSnapshot,
};
use agent_providers::{
    bootstrap_control_plane, ControlPlanePaths, PathAnchors, ProviderService,
    ProviderServiceOptions, ACP_REGISTRY_SOURCE, ACP_TRUSTED_ICON_PREFIX,
};
use asset_service::ai_orchestration::{CardTranslationInput, PromptOptimizationInput};
use asset_service::AppService;
use asset_service::RuntimeRole;
use serde_json::{json, Value};

/// The golden triangle the gate always verifies unless `--provider` narrows it.
const GOLDEN_TRIANGLE: [&str; 3] = ["opencode", "antigravity", "codex"];

/// Optional engines verified only when the host has them installed.
///
/// `claude` owns a seeded default instance, so selecting it runs the full phase-B matrix.
/// `codebuddy` has a first-class driver but this build seeds **no** default slot for it and its
/// vendor OAuth handshake is unverified (#418 deliberately refuses to guess the login command),
/// so selecting it yields an explicit `skipped` with a reason instead of a fake pass.
const OPTIONAL_ENGINES: [&str; 2] = ["claude", "codebuddy"];

/// Engines that must be admitted to the stateless-ephemeral workload class and therefore
/// carry the real business end-to-end matrix in phase D.
const ADMITTED_BUSINESS_ENGINES: [&str; 2] = ["opencode", "codex"];

/// Lower bound for the live official CDN catalog.
///
/// The upstream document carried 46 entries on 2026-12-07 and drifts over time, so this is
/// a structural lower bound rather than an equality assertion.
const MIN_MARKET_ENTRIES: usize = 20;

/// Antigravity releases this gate has observed **without** `sessionCapabilities.delete`.
///
/// The expectation is pinned to the observed release on purpose. A future Antigravity
/// upgrade that starts advertising `delete` must make this gate fail loudly so a human
/// re-accepts it — never silently pass on a stale assumption, and never silently flip the
/// gate green because the assertion was written as "whatever the host says".
const ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS: [&str; 1] = ["1.5.25"];

/// Upper bound for one business request (translation / optimization).
const BUSINESS_TIMEOUT: Duration = Duration::from_secs(120);

const REPORT_BEGIN: &str = "ASSETIWEAVE_VERIFY_REPORT_BEGIN";
const REPORT_END: &str = "ASSETIWEAVE_VERIFY_REPORT_END";

// ---------------------------------------------------------------------------
// entry point
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires locally installed and signed-in provider CLIs and network access"]
async fn providers_live_verify() {
    if !live_verify_enabled() {
        eprintln!(
            "ASSETIWEAVE_PROVIDERS_LIVE_VERIFY is not 1; skipping the providers live verify gate"
        );
        return;
    }

    let config = VerifyConfig::from_env();
    let (report, failures) = run_verify(&config).await;
    emit_report(&report);

    assert!(
        failures.is_empty(),
        "providers live verify failed: {}",
        failures.join(" | ")
    );
}

fn live_verify_enabled() -> bool {
    std::env::var("ASSETIWEAVE_PROVIDERS_LIVE_VERIFY")
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

/// Everything the node wrapper selects, resolved once before any I/O.
struct VerifyConfig {
    providers: Vec<String>,
    skip_market: bool,
    skip_business: bool,
}

impl VerifyConfig {
    fn from_env() -> Self {
        let providers = std::env::var("ASSETIWEAVE_VERIFY_PROVIDERS")
            .ok()
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|items| !items.is_empty())
            .unwrap_or_else(|| GOLDEN_TRIANGLE.iter().map(|id| id.to_string()).collect());

        Self {
            providers,
            skip_market: env_flag("ASSETIWEAVE_VERIFY_SKIP_MARKET"),
            skip_business: env_flag("ASSETIWEAVE_VERIFY_SKIP_AI"),
        }
    }

    fn selects(&self, provider: &str) -> bool {
        self.providers.iter().any(|id| id == provider)
    }
}

/// Collects human-readable failure lines; the JSON summary mirrors the same verdict.
#[derive(Default)]
struct Recorder {
    failures: Vec<String>,
    warnings: Vec<String>,
}

impl Recorder {
    fn fail(&mut self, scope: &str, message: impl Into<String>) {
        let line = format!("{scope}: {}", message.into());
        eprintln!("[providers-live] FAIL {line}");
        self.failures.push(line);
    }

    /// Records a condition that must be visible in the report but does not fail the gate.
    fn warn(&mut self, scope: &str, message: impl Into<String>) {
        let line = format!("{scope}: {}", message.into());
        eprintln!("[providers-live] WARN {line}");
        self.warnings.push(line);
    }

    fn failed_in(&self, scope: &str) -> bool {
        let prefix = format!("{scope}:");
        self.failures.iter().any(|line| line.starts_with(&prefix))
    }
}

fn emit_report(report: &Value) {
    println!("{REPORT_BEGIN}");
    println!(
        "{}",
        serde_json::to_string_pretty(report).expect("serialize the verification report")
    );
    println!("{REPORT_END}");
}

// ---------------------------------------------------------------------------
// orchestration
// ---------------------------------------------------------------------------

async fn run_verify(config: &VerifyConfig) -> (Value, Vec<String>) {
    let mut recorder = Recorder::default();

    let sandbox = match tempfile::Builder::new()
        .prefix("aiw-providers-live-")
        .tempdir()
    {
        Ok(dir) => dir,
        Err(error) => {
            recorder.fail(
                "sandbox",
                format!("could not create the isolated home: {error}"),
            );
            return (empty_report(config, None), recorder.failures);
        }
    };
    let home = sandbox.path().join("home");
    if let Err(error) = fs::create_dir_all(&home) {
        recorder.fail(
            "sandbox",
            format!("could not create {}: {error}", home.display()),
        );
        return (empty_report(config, Some(&home)), recorder.failures);
    }

    // The unique directory name of this run's sandbox. Every external session row/file this
    // run could possibly create carries it in its `directory` / `cwd`, which is what makes
    // "did *we* leave residue?" answerable without being fooled by unrelated host activity.
    let sandbox_marker = sandbox
        .path()
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "aiw-providers-live-unknown".to_string());

    // Non-destructive isolation: every managed root the app or the provider control plane
    // resolves from `ASSETIWEAVE_HOME` (control plane DB, app DB, probe scratch,
    // execution scratch) now lives inside this temp directory and disappears on drop.
    std::env::set_var("ASSETIWEAVE_HOME", &home);

    let paths = ControlPlanePaths::rooted_at(&home);
    // Engine login state must stay real: only the *cache* anchor is redirected so the
    // execution workspace does not land in the host's user cache directory.
    let mut anchors = PathAnchors::current();
    anchors.cache = home.join("cache");

    if !paths.database_path.starts_with(&home) {
        recorder.fail(
            "isolation",
            format!(
                "control plane database escaped the sandbox: {}",
                paths.database_path.display()
            ),
        );
    }

    let bootstrap = match bootstrap_control_plane(
        ProviderServiceOptions {
            paths: Some(paths.clone()),
            anchors: Some(anchors.clone()),
            manifest_cache_path: Some(home.join("model-manifest.json")),
            ..ProviderServiceOptions::default()
        },
        true,
        |paths| {
            agent_engine::drivers::builtin::builtin_provider_adapters(
                paths.home_dir.join("generic-acp"),
                paths.home_dir.join("antigravity"),
                paths.home_dir.join("runtimes"),
                paths
                    .home_dir
                    .join("local-data")
                    .join("provider-accounts")
                    .join("antigravity"),
            )
        },
    )
    .await
    {
        Ok(bootstrap) => bootstrap,
        Err(error) => {
            recorder.fail("control-plane", format!("bootstrap failed: {error}"));
            return (empty_report(config, Some(&home)), recorder.failures);
        }
    };

    let seeded = bootstrap
        .service
        .list_instances()
        .await
        .map(|records| {
            records
                .iter()
                .map(|record| record.config.instance_id.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // Baseline must be taken before the very first probe: phase B itself is one of the
    // things that must leave nothing behind.
    let baseline = ExternalSessions::capture(config, &mut recorder);

    let market = if config.skip_market {
        json!({ "status": "skipped", "reason": "--skip-market" })
    } else {
        market_phase(&bootstrap.service, &mut recorder).await
    };

    let engines = engine_phase(
        &bootstrap.service,
        &seeded,
        &config.providers,
        &mut recorder,
    )
    .await;

    let after_probes = ExternalSessions::capture(config, &mut recorder);

    let app = match build_app_service(&home, &bootstrap).await {
        Ok(service) => Some(service),
        Err(error) => {
            recorder.fail("business", format!("app runtime bootstrap failed: {error}"));
            None
        }
    };

    let gating = match app.as_ref() {
        Some(service) => {
            gating_phase(&bootstrap, service, config, &sandbox_marker, &mut recorder).await
        }
        None => json!({ "status": "skipped", "reason": "app runtime unavailable" }),
    };

    let business = if config.skip_business {
        json!({ "status": "skipped", "reason": "--skip-ai" })
    } else {
        match app.as_ref() {
            Some(service) => business_phase(service, config, &mut recorder).await,
            None => json!({ "status": "failed", "error": "app runtime unavailable" }),
        }
    };

    let after_business = ExternalSessions::capture(config, &mut recorder);

    // #420 · 账号资产真机验收。三个阶段全部在临时目录与只读源目录内闭环：
    // E 外部账号库只读导入预览 + 源目录 100% 零改动；
    // F 受管 AuthOverlay 单层软链物化 + 零残留握手联通；
    // G Antigravity ManualOnly 配额策略零自动触发。
    let import_readonly = import_readonly_phase(&bootstrap.service, &mut recorder).await;
    let auth_overlay = auth_overlay_phase(
        &bootstrap.service,
        &home,
        config,
        &sandbox_marker,
        &mut recorder,
    )
    .await;
    let manual_only = manual_only_phase(&bootstrap.service, &mut recorder).await;

    let scratch = scratch_report(&home, &mut recorder);
    let external = external_report(
        &baseline,
        &after_probes,
        &after_business,
        &sandbox_marker,
        config,
        &mut recorder,
    );

    let ok = recorder.failures.is_empty();
    let report = json!({
        "ok": ok,
        "generatedAt": chrono::Utc::now().to_rfc3339(),
        "home": home.display().to_string(),
        "databasePath": paths.database_path.display().to_string(),
        "isolated": true,
        "providers": config.providers,
        "seededInstances": seeded,
        "market": market,
        "engines": engines,
        "gating": gating,
        "business": business,
        "importReadOnly": import_readonly,
        "authOverlay": auth_overlay,
        "manualOnly": manual_only,
        "scratch": scratch,
        "externalSessions": external,
        "failures": recorder.failures,
        "warnings": recorder.warnings,
    });
    (report, recorder.failures)
}

fn empty_report(config: &VerifyConfig, home: Option<&Path>) -> Value {
    json!({
        "ok": false,
        "generatedAt": chrono::Utc::now().to_rfc3339(),
        "home": home.map(|path| path.display().to_string()),
        "isolated": true,
        "providers": config.providers,
        "market": { "status": "skipped", "reason": "aborted" },
        "engines": [],
        "gating": { "status": "skipped", "reason": "aborted" },
        "business": { "status": "skipped", "reason": "aborted" },
        "importReadOnly": { "status": "skipped", "reason": "aborted" },
        "authOverlay": { "status": "skipped", "reason": "aborted" },
        "manualOnly": { "status": "skipped", "reason": "aborted" },
        "scratch": { "probeEntries": 0, "executionEntries": 0 },
        "externalSessions": { "status": "skipped", "reason": "aborted" },
        "failures": [],
        "warnings": [],
    })
}

/// Boots the throw-away business runtime on top of the real control plane.
///
/// The execution port is the *real* `AssetCoreExecutionBridge`, so the business entry points
/// exercise the production pre-spawn capability gate rather than a double.
async fn build_app_service(
    home: &Path,
    bootstrap: &agent_providers::ControlPlaneBootstrap,
) -> Result<AppService, String> {
    let db_path = home.join("app.sqlite");
    let runtime = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .map_err(|error| error.to_string())?;
    runtime.replace_execution_port(bootstrap.execution_bridge.clone());
    Ok(AppService::from_runtime(&runtime))
}

// ---------------------------------------------------------------------------
// phase A · official CDN marketplace
// ---------------------------------------------------------------------------

async fn market_phase(service: &ProviderService, recorder: &mut Recorder) -> Value {
    let started = Instant::now();
    let catalog = match service.acp_market_catalog(ACP_REGISTRY_SOURCE).await {
        Ok(catalog) => catalog,
        Err(error) => {
            recorder.fail("market", format!("official CDN fetch failed: {error}"));
            return json!({
                "status": "failed",
                "source": ACP_REGISTRY_SOURCE,
                "elapsedMs": elapsed_ms(started),
                "error": error.to_string(),
            });
        }
    };

    let entries = catalog.entries.len();
    let mut icons = 0usize;
    let mut violations: Vec<String> = Vec::new();
    let mut missing_id = 0usize;
    for entry in &catalog.entries {
        if entry.id.trim().is_empty() {
            missing_id += 1;
        }
        if let Some(icon) = entry.icon_url.as_deref() {
            icons += 1;
            if !icon.starts_with(ACP_TRUSTED_ICON_PREFIX) {
                violations.push(icon.to_string());
            }
        }
    }

    let state = catalog.source.as_str();
    if catalog.is_offline() {
        recorder.fail(
            "market",
            format!("served an offline snapshot ({state}); the official CDN was not reachable"),
        );
    }
    if entries < MIN_MARKET_ENTRIES {
        recorder.fail(
            "market",
            format!("only {entries} usable entries; expected at least {MIN_MARKET_ENTRIES}"),
        );
    }
    if !violations.is_empty() {
        recorder.fail(
            "market",
            format!("icon metadata outside the trusted CDN host: {violations:?}"),
        );
    }
    if missing_id > 0 {
        recorder.fail("market", format!("{missing_id} entries have an empty id"));
    }
    if icons == 0 {
        recorder.fail("market", "no entry carried a brand icon");
    }

    json!({
        "status": if recorder.failed_in("market") { "failed" } else { "passed" },
        "source": ACP_REGISTRY_SOURCE,
        "state": state,
        "entries": entries,
        "iconEntries": icons,
        "iconViolations": violations,
        "minEntries": MIN_MARKET_ENTRIES,
        "trustedIconPrefix": ACP_TRUSTED_ICON_PREFIX,
        "notice": catalog.notice,
        "elapsedMs": elapsed_ms(started),
    })
}

// ---------------------------------------------------------------------------
// phase B · golden triangle handshake + capability truth
// ---------------------------------------------------------------------------

async fn engine_phase(
    service: &ProviderService,
    seeded: &[String],
    providers: &[String],
    recorder: &mut Recorder,
) -> Vec<Value> {
    let mut entries = Vec::new();
    for provider in providers {
        let required = GOLDEN_TRIANGLE.contains(&provider.as_str());
        let optional = OPTIONAL_ENGINES.contains(&provider.as_str());
        if !required && !optional {
            recorder.fail(
                "engine",
                format!(
                    "unknown provider '{provider}'; expected opencode / antigravity / codex / claude / codebuddy"
                ),
            );
            continue;
        }
        let Ok(instance) = ProviderInstanceId::parse(provider) else {
            recorder.fail("engine", format!("'{provider}' is not a valid instance id"));
            continue;
        };
        if !seeded.iter().any(|id| id == provider) {
            if required {
                recorder.fail(
                    "engine",
                    format!("no default instance was seeded for '{provider}' (seeded: {seeded:?})"),
                );
                entries.push(json!({
                    "id": provider,
                    "status": "failed",
                    "required": true,
                    "error": "instance not seeded",
                }));
            } else {
                // An optional engine with no seeded default slot is reported, never faked.
                recorder.warn(
                    "engine",
                    format!(
                        "'{provider}' has no seeded default instance in this build; phase B is skipped for it"
                    ),
                );
                entries.push(json!({
                    "id": provider,
                    "status": "skipped",
                    "required": false,
                    "optional": true,
                    "reason": "no default instance is seeded for this engine in this build",
                }));
            }
            continue;
        }

        let started = Instant::now();
        let (outcome, attempts, retry_reason) = probe_with_retry(service, &instance).await;
        let elapsed = elapsed_ms(started);

        match outcome {
            Ok(snapshot) => {
                let ready = snapshot.state == ProviderHealthState::Ready;
                let models = snapshot.models.len();
                let version_note = snapshot
                    .version
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .is_none()
                    .then(|| "该引擎不在握手中回报二进制版本（不判失败）".to_string());
                if !ready {
                    recorder.fail(
                        "engine",
                        format!(
                            "{provider}: state={:?} message={:?}",
                            snapshot.state, snapshot.message
                        ),
                    );
                }
                if models == 0 {
                    recorder.fail("engine", format!("{provider}: dynamic model list is empty"));
                }
                if retry_reason.is_some() {
                    eprintln!(
                        "[providers-live] {provider}: retried once after {}",
                        retry_reason.as_deref().unwrap_or("a transient failure")
                    );
                }
                let capabilities = capability_truth(provider, &snapshot, recorder);
                let capability_ok = capabilities["status"] == json!("passed");
                entries.push(engine_entry(
                    provider,
                    ready && models > 0 && capability_ok,
                    &snapshot,
                    capabilities,
                    elapsed,
                    attempts,
                    retry_reason,
                    version_note,
                ));
            }
            Err(error) => {
                recorder.fail(
                    "engine",
                    format!("{provider}: probe failed after {attempts} attempt(s): {error}"),
                );
                entries.push(json!({
                    "id": provider,
                    "status": "failed",
                    "attempts": attempts,
                    "retried": attempts > 1,
                    "retryReason": retry_reason,
                    "elapsedMs": elapsed,
                    "error": error,
                }));
            }
        }
    }
    entries
}

/// Asserts the capability snapshot an active probe produced, and returns the observed truth.
///
/// The verdict never branches on a driver kind inside the gate itself: the expectations
/// below are *acceptance expectations about this host*, written out explicitly so a live
/// divergence fails loudly instead of being papered over.
fn capability_truth(
    provider: &str,
    snapshot: &ProviderStatusSnapshot,
    recorder: &mut Recorder,
) -> Value {
    let capabilities = &snapshot.capabilities;
    let probed_version = snapshot
        .probed_version
        .clone()
        .filter(|value| !value.trim().is_empty());
    let probe_state = probe_state_code(capabilities.probe_state);

    let mut problems: Vec<String> = Vec::new();

    // Every actively probed engine must bind its verdicts to an observed release.
    if probed_version.is_none() {
        problems.push("probed_version 为空：能力结论没有绑定到任何实测版本".to_string());
    }
    if !capabilities.probe_state.is_confirmed() {
        problems.push(format!(
            "probe_state={probe_state}：主动探活后能力快照仍未确认"
        ));
    }

    // Per-engine expectations about the stateless-ephemeral admission key.
    let (expected_ephemeral, expectation) = match provider {
        "codex" => (
            Some(true),
            "Codex 以 `thread/start { ephemeral: true }` 原生满足无痕单次执行".to_string(),
        ),
        "opencode" => (
            Some(true),
            "OpenCode 必须在握手中宣告 `sessionCapabilities.delete`".to_string(),
        ),
        "claude" => (
            Some(true),
            "Claude 以 `--no-session-persistence` 原生满足无痕单次执行".to_string(),
        ),
        "antigravity" => {
            let version = probed_version
                .clone()
                .unwrap_or_else(|| "<unknown>".to_string());
            if ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS.contains(&version.as_str()) {
                (
                    Some(false),
                    format!(
                        "Antigravity {version} 属于已钉死的「未宣告 delete」版本集合，\
                         必须诚实回报 false"
                    ),
                )
            } else {
                (
                    None,
                    format!(
                        "Antigravity {version} 不在已钉死的版本集合 {:?} 中；\
                         该门禁必须由人重新验收后再放行",
                        ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS
                    ),
                )
            }
        }
        _ => (None, "该引擎不在本门禁的能力期望表内".to_string()),
    };

    match expected_ephemeral {
        Some(expected) if capabilities.supports_ephemeral_session != expected => {
            problems.push(format!(
                "supports_ephemeral_session={}，期望 {expected}（{expectation}）",
                capabilities.supports_ephemeral_session
            ))
        }
        Some(_) => {}
        None => problems.push(expectation.clone()),
    }

    // `opencode` proves the ACP path specifically: the admission key is only true because
    // `sessionCapabilities.delete` was detected, so the protocol-level flag is asserted too.
    if provider == "opencode" && !capabilities.supports_native_session_delete {
        problems.push(
            "supports_native_session_delete=false：握手未识别到 `sessionCapabilities.delete`"
                .to_string(),
        );
    }
    // The same protocol-level flag must stay false for a release pinned as not declaring it.
    if provider == "antigravity"
        && expected_ephemeral == Some(false)
        && capabilities.supports_native_session_delete
    {
        problems.push(
            "supports_native_session_delete=true：钉死版本集合内的 Antigravity 不应宣告 delete"
                .to_string(),
        );
    }

    for problem in &problems {
        recorder.fail("capability", format!("{provider}: {problem}"));
    }

    json!({
        "status": if problems.is_empty() { "passed" } else { "failed" },
        "probedVersion": probed_version,
        "probeState": probe_state,
        "supportsEphemeralSession": capabilities.supports_ephemeral_session,
        "supportsNativeSessionDelete": capabilities.supports_native_session_delete,
        "supportsNativeResume": capabilities.supports_native_resume,
        "supportsNativeSessionList": capabilities.supports_native_session_list,
        "supportsNativeFork": capabilities.supports_native_fork,
        "supportsTextGeneration": capabilities.supports_text_generation,
        "supportsMcpTools": capabilities.supports_mcp_tools,
        "supportsImageInput": capabilities.supports_image_input,
        "supportsAudioInput": capabilities.supports_audio_input,
        "supportsEmbeddedContext": capabilities.supports_embedded_context,
        "expectedEphemeralSession": expected_ephemeral,
        "expectation": expectation,
        "pinnedNoDeleteVersions": ANTIGRAVITY_NO_SESSION_DELETE_VERSIONS,
        "problems": problems,
    })
}

fn probe_state_code(state: CapabilityProbeState) -> &'static str {
    match state {
        CapabilityProbeState::Unprobed => "unprobed",
        CapabilityProbeState::Confirmed => "confirmed",
        CapabilityProbeState::VersionChangedNeedsRevalidation => {
            "version_changed_needs_revalidation"
        }
        CapabilityProbeState::ConfigChangedNeedsRevalidation => "config_changed_needs_revalidation",
    }
}

#[allow(clippy::too_many_arguments)]
fn engine_entry(
    provider: &str,
    passed: bool,
    snapshot: &ProviderStatusSnapshot,
    capabilities: Value,
    elapsed_ms: u128,
    attempts: u32,
    retry_reason: Option<String>,
    version_note: Option<String>,
) -> Value {
    json!({
        "id": provider,
        "status": if passed { "passed" } else { "failed" },
        "health": health_code(snapshot.state),
        "driver": snapshot.driver.to_string(),
        "version": snapshot.version,
        "probedVersion": snapshot.probed_version,
        "models": snapshot.models.len(),
        "modelSample": snapshot.models.iter().take(3).map(|model| model.slug.clone()).collect::<Vec<_>>(),
        "authStatus": format!("{:?}", snapshot.auth_status).to_lowercase(),
        "message": snapshot.message,
        "capabilities": capabilities,
        "elapsedMs": elapsed_ms,
        "attempts": attempts,
        "retried": retry_reason.is_some(),
        "retryReason": retry_reason,
        "versionNote": version_note,
    })
}

fn health_code(state: ProviderHealthState) -> &'static str {
    match state {
        ProviderHealthState::Ready => "ready",
        ProviderHealthState::Warning => "warning",
        ProviderHealthState::Error => "error",
        ProviderHealthState::Disabled => "disabled",
    }
}

/// One probe plus at most one retry.
///
/// Codex has a known upstream transient (`workspace routing discovery timed out`, roughly
/// one run in four). A retry is allowed once for *any* engine, but it is always recorded so
/// the report can say "passed after a retry" instead of silently swallowing the first miss.
async fn probe_with_retry(
    service: &ProviderService,
    instance: &ProviderInstanceId,
) -> (Result<ProviderStatusSnapshot, String>, u32, Option<String>) {
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        let outcome = match service.probe_active(instance).await {
            Ok(snapshot) => Ok(snapshot),
            Err(error) => Err(error.to_string()),
        };
        let acceptable = match &outcome {
            Ok(snapshot) => {
                snapshot.state == ProviderHealthState::Ready && !snapshot.models.is_empty()
            }
            Err(_) => false,
        };
        if acceptable || attempts >= 2 {
            let reason = if attempts > 1 {
                Some(match &outcome {
                    Ok(snapshot) => format!(
                        "first attempt was state={} models={}",
                        health_code(snapshot.state),
                        snapshot.models.len()
                    ),
                    Err(error) => format!("first attempt failed: {error}"),
                })
            } else {
                None
            };
            return (outcome, attempts, reason);
        }
    }
}

// ---------------------------------------------------------------------------
// phase C · capability gating rejection
// ---------------------------------------------------------------------------

/// Aims a stateless one-shot at `antigravity` and proves it never reaches a child process.
///
/// Two independent refusals are asserted:
/// 1. the **execution port** refuses with `unsupported_capability` — the pre-spawn gate;
/// 2. the **business boundary** refuses to dispatch at all (`ai_binding_needs_repair`).
///
/// "Before spawning" is proven structurally, not by timing: `admit_capabilities` is the only
/// producer of `unsupported_capability`, it reads control-plane rows only, and the execution
/// scratch directory — created inside `run_one_shot` — must not appear.
async fn gating_phase(
    bootstrap: &agent_providers::ControlPlaneBootstrap,
    service: &AppService,
    config: &VerifyConfig,
    sandbox_marker: &str,
    recorder: &mut Recorder,
) -> Value {
    const GATED_ENGINE: &str = "antigravity";

    if !config.selects(GATED_ENGINE) {
        return json!({
            "status": "skipped",
            "reason": format!("{GATED_ENGINE} 不在 --provider 选择内"),
        });
    }
    let Ok(instance) = ProviderInstanceId::parse(GATED_ENGINE) else {
        recorder.fail(
            "gating",
            format!("'{GATED_ENGINE}' is not a valid instance id"),
        );
        return json!({ "status": "failed", "error": "invalid instance id" });
    };

    let started = Instant::now();
    let scratch_root = PathAnchors::current().cache.join("execution-scratch");
    let scratch_before = entry_count(&scratch_root);
    let sessions_before = ExternalSessions::capture(config, recorder);

    // --- 1 · execution port (pre-spawn gate) --------------------------------------
    let request = AgentExecutionRequest {
        execution_id: uuid::Uuid::new_v4().to_string(),
        target: AgentExecutionTarget::for_instance(instance.clone()),
        purpose: AgentExecutionPurpose::Translation,
        mode: AgentExecutionMode::OneShot,
        prompt: "Translate the sentence 'Hello, world.' into Simplified Chinese. Reply with the translation only.".to_string(),
        structured_input: None,
        limits: AgentExecutionLimits::default(),
        recall_tools: None,
        extra_env: Default::default(),
        approval_hook: None,
        cancellation: ExecutionCancellation::new(),
        observer: None,
    };
    let port_started = Instant::now();
    let port_outcome = bootstrap.execution_bridge.execute(request).await;
    let port_elapsed = elapsed_ms(port_started);

    let port = match port_outcome {
        Err(error) => {
            let code = error.code().to_string();
            let (missing, unconfirmed) = match &error {
                AgentExecutionPortError::UnsupportedCapability {
                    missing,
                    unconfirmed,
                    ..
                } => (missing.clone(), *unconfirmed),
                _ => (Vec::new(), false),
            };
            if code != "unsupported_capability" {
                recorder.fail(
                    "gating",
                    format!("执行门面以 {code} 拒绝，期望 unsupported_capability：{error}"),
                );
            }
            if unconfirmed {
                recorder.fail(
                    "gating",
                    format!(
                        "{GATED_ENGINE} 已主动探活，门控却回报 unconfirmed=true（缺失列表为空），\
                         这与「实测不支持」不是同一件事"
                    ),
                );
            } else if !missing.iter().any(|item| item == "ephemeral_session") {
                recorder.fail(
                    "gating",
                    format!("门控缺失能力列表未包含 ephemeral_session：{missing:?}"),
                );
            }
            json!({
                "status": "rejected",
                "code": code,
                "missing": missing,
                "unconfirmed": unconfirmed,
                "message": error.to_string(),
                "elapsedMs": port_elapsed,
            })
        }
        Ok(response) => {
            recorder.fail(
                "gating",
                format!(
                    "门控放行了不支持无痕会话的 {GATED_ENGINE}：返回 {} 字符",
                    response.text.chars().count()
                ),
            );
            json!({
                "status": "admitted",
                "chars": response.text.chars().count(),
                "elapsedMs": port_elapsed,
            })
        }
    };

    let scratch_after = entry_count(&scratch_root);
    if scratch_after != scratch_before {
        recorder.fail(
            "gating",
            format!(
                "被拒绝的执行仍然创建了执行临时目录（before={scratch_before} after={scratch_after}），\
                 说明门控没有在拉起子进程之前拦截"
            ),
        );
    }

    // --- 2 · business boundary ---------------------------------------------------
    let business = match bind_all_slots(service, GATED_ENGINE).await {
        Err(error) => {
            recorder.fail("gating", format!("保存绑定失败：{error}"));
            json!({ "status": "failed", "error": error })
        }
        Ok(()) => {
            let view = match service.ai_business_bindings().await {
                Ok(view) => view,
                Err(error) => {
                    recorder.fail("gating", format!("读取绑定视图失败：{error}"));
                    return json!({
                        "status": "failed",
                        "engine": GATED_ENGINE,
                        "port": port,
                        "error": error.to_string(),
                    });
                }
            };
            let slot = view
                .slots
                .iter()
                .find(|slot| slot.slot == AiBusinessSlot::TranslationCard.as_str());
            let (repair_reason, missing_capabilities, selectable) = match slot {
                Some(slot) => (
                    slot.repair_reason.map(|reason| reason.as_str().to_string()),
                    slot.missing_capabilities.clone(),
                    slot.candidates
                        .iter()
                        .find(|candidate| candidate.instance_id == GATED_ENGINE)
                        .map(|candidate| candidate.selectable)
                        .unwrap_or(false),
                ),
                None => (None, Vec::new(), false),
            };
            if repair_reason.as_deref() != Some("capability_missing") {
                recorder.fail(
                    "gating",
                    format!(
                        "translation.card 绑定 {GATED_ENGINE} 后的 repairReason={repair_reason:?}，\
                         期望 capability_missing"
                    ),
                );
            }
            if !missing_capabilities
                .iter()
                .any(|item| item == "ephemeral_session")
            {
                recorder.fail(
                    "gating",
                    format!(
                        "绑定视图未把 ephemeral_session 列为缺失能力：{missing_capabilities:?}"
                    ),
                );
            }
            if selectable {
                recorder.fail(
                    "gating",
                    format!("{GATED_ENGINE} 在无状态任务候选中仍可选（selectable=true）"),
                );
            }

            let request = CardTranslationInput {
                text: "Translate the sentence 'Hello, world.' into Simplified Chinese. Reply with the translation only.".to_string(),
                target_language: Some("简体中文".to_string()),
                custom_instructions: None,
                part_id: None,
                record_kind: None,
                persist: Some(false),
            };
            let outcome = tokio::time::timeout(
                BUSINESS_TIMEOUT,
                service.ai_orchestration().run_card_translation(request),
            )
            .await;
            let code = match outcome {
                Ok(Err(error)) => {
                    let code = error.code();
                    if code != "ai_binding_needs_repair" {
                        recorder.fail(
                            "gating",
                            format!(
                                "业务边界以 {code} 拒绝，期望 ai_binding_needs_repair：{error}"
                            ),
                        );
                    }
                    code
                }
                Ok(Ok(result)) => {
                    recorder.fail(
                        "gating",
                        format!(
                            "业务边界放行了不支持无痕会话的 {GATED_ENGINE}：返回 {} 字符",
                            result.translated_text.chars().count()
                        ),
                    );
                    "admitted".to_string()
                }
                Err(_) => {
                    recorder.fail("gating", "业务边界请求超时（说明它真的去执行了）");
                    "timeout".to_string()
                }
            };
            json!({
                "status": if code == "ai_binding_needs_repair" { "rejected" } else { "admitted" },
                "code": code,
                "repairReason": repair_reason,
                "missingCapabilities": missing_capabilities,
                "candidateSelectable": selectable,
            })
        }
    };

    // --- 3 · no external session appeared ----------------------------------------
    let sessions_after = ExternalSessions::capture(config, recorder);
    let residue = sessions_after.residue_since(&sessions_before, sandbox_marker);
    if !residue.antigravity.is_empty() {
        recorder.fail(
            "gating",
            format!(
                "被拒绝的执行仍在 Antigravity 外部存储留下了 {} 条新会话：{:?}",
                residue.antigravity.len(),
                residue.antigravity
            ),
        );
    }
    if !residue.ours.is_empty() {
        recorder.fail(
            "gating",
            format!("被拒绝的执行留下了本轮归属的残留：{:?}", residue.ours),
        );
    }

    json!({
        "status": if recorder.failed_in("gating") { "failed" } else { "passed" },
        "engine": GATED_ENGINE,
        "slot": AiBusinessSlot::TranslationCard.as_str(),
        "port": port,
        "business": business,
        "executionScratch": { "before": scratch_before, "after": scratch_after },
        "antigravityConversations": {
            "before": sessions_before.antigravity_conversations.len(),
            "after": sessions_after.antigravity_conversations.len(),
            "new": residue.antigravity,
        },
        "foreign": residue.foreign,
        "elapsedMs": elapsed_ms(started),
    })
}

// ---------------------------------------------------------------------------
// phase D · business end-to-end through the four-slot binding contract
// ---------------------------------------------------------------------------

async fn business_phase(
    service: &AppService,
    config: &VerifyConfig,
    recorder: &mut Recorder,
) -> Value {
    let started = Instant::now();
    let engines: Vec<&str> = ADMITTED_BUSINESS_ENGINES
        .iter()
        .copied()
        .filter(|engine| config.selects(engine))
        .collect();

    if engines.is_empty() {
        return json!({
            "status": "skipped",
            "reason": "本次 --provider 选择内没有准入引擎（opencode / codex）",
        });
    }

    let mut runs: Vec<Value> = Vec::new();
    let mut bindings: Vec<Value> = Vec::new();

    for engine in &engines {
        // Every slot is bound to the engine under test through the #407 settings contract;
        // the request itself carries no agent id, so a missing binding would be an explicit
        // `ai_binding_needs_repair` rather than a silent fallback.
        if let Err(error) = bind_all_slots(service, engine).await {
            recorder.fail(
                "business",
                format!("binding save failed for {engine}: {error}"),
            );
            runs.push(json!({
                "slot": AiBusinessSlot::TranslationCard.as_str(),
                "engine": engine,
                "status": "failed",
                "error": error,
            }));
            continue;
        }

        let view = match service.ai_business_bindings().await {
            Ok(view) => view,
            Err(error) => {
                recorder.fail("business", format!("reading bindings failed: {error}"));
                continue;
            }
        };
        for slot in &view.slots {
            bindings.push(json!({
                "slot": slot.slot,
                "engine": engine,
                "workloadClass": slot.workload_class,
                "requiredCapabilities": slot.required_capabilities,
                "providerInstanceId": slot.provider_instance_id,
                "repairReason": slot.repair_reason.map(|reason| reason.as_str().to_string()),
                "missingCapabilities": slot.missing_capabilities,
            }));
            if let Some(reason) = slot.repair_reason {
                recorder.fail(
                    "business",
                    format!(
                        "{engine}: 槽位 {} 绑定需修复（{}，缺失 {:?}）",
                        slot.slot,
                        reason.as_str(),
                        slot.missing_capabilities
                    ),
                );
            }
        }

        runs.push(run_translation_attempt(service, engine).await);
        runs.push(run_optimization_attempt(service, engine).await);
    }

    // Verdict. A failure that violates one of *our* guarantees is always hard; an upstream
    // environment failure (this account cannot serve the model, the gateway is unreachable) is
    // an environment verdict, so it is recorded with its real message and only hard-failed
    // when `ASSETIWEAVE_VERIFY_REQUIRE_NATIVE=1` — or when no engine completed the matrix at
    // all, because then the gate would be green without proving anything.
    let mut completed_engines: Vec<&str> = Vec::new();
    let mut upstream_gaps: Vec<String> = Vec::new();
    for engine in &engines {
        let engine_runs: Vec<&Value> = runs
            .iter()
            .filter(|run| run["engine"].as_str() == Some(*engine))
            .collect();
        let all_passed = engine_runs.len() == 2
            && engine_runs
                .iter()
                .all(|run| run["status"].as_str() == Some("passed"));
        if all_passed {
            completed_engines.push(engine);
            continue;
        }
        for run in engine_runs {
            let classification = run["classification"].as_str().unwrap_or("unknown");
            let error = run["error"].as_str().unwrap_or("unknown error");
            match classification {
                "passed" => {}
                "guarantee_violation" => recorder.fail(
                    "business",
                    format!(
                        "{engine}: {} 违反本仓自身护栏（{}）：{error}",
                        run["slot"].as_str().unwrap_or("?"),
                        run["code"].as_str().unwrap_or("?")
                    ),
                ),
                _ => upstream_gaps.push(format!(
                    "{engine}/{}: {}",
                    run["slot"].as_str().unwrap_or("?"),
                    error
                )),
            }
        }
    }

    if completed_engines.is_empty() {
        recorder.fail(
            "business",
            format!("没有任何准入引擎跑通业务矩阵（尝试过 {engines:?}）"),
        );
    }
    if !upstream_gaps.is_empty() {
        let message = format!(
            "上游环境未覆盖（不判失败，可用 ASSETIWEAVE_VERIFY_REQUIRE_NATIVE=1 升为硬失败）：{}",
            upstream_gaps.join("; ")
        );
        if require_native() {
            recorder.fail("business", message);
        } else {
            recorder.warn("business", message);
        }
    }

    json!({
        "status": if recorder.failed_in("business") { "failed" } else { "passed" },
        "engines": engines,
        "completedEngines": completed_engines,
        "upstreamGaps": upstream_gaps,
        "bindings": bindings,
        "runs": runs,
        "elapsedMs": elapsed_ms(started),
    })
}

/// `ASSETIWEAVE_VERIFY_REQUIRE_NATIVE=1` turns an upstream environment gap into a hard
/// failure, so a maintainer on a fully wired machine can demand real native coverage.
fn require_native() -> bool {
    env_flag("ASSETIWEAVE_VERIFY_REQUIRE_NATIVE")
}

/// Failure codes that mean one of **our** guarantees was violated. These are never
/// downgraded to an environment note.
const GUARANTEE_VIOLATION_CODES: [&str; 6] = [
    "tool_call_denied",
    "unsupported_capability",
    "interactive_request_unsupported",
    "output_limit",
    "empty_output",
    "session_closed_without_terminal",
];

fn classify_failure(code: &str) -> &'static str {
    if GUARANTEE_VIOLATION_CODES.contains(&code) {
        "guarantee_violation"
    } else {
        "upstream_environment"
    }
}

/// Points all four AI business slots at `engine` (#407).
///
/// The business chains read their binding from app settings; the request itself no longer
/// carries an agent id, so the live gate must bind explicitly.
async fn bind_all_slots(service: &AppService, engine: &str) -> Result<(), String> {
    let bindings: serde_json::Map<String, Value> = AiBusinessSlot::ALL
        .into_iter()
        .map(|slot| {
            (
                slot.as_str().to_string(),
                json!({ "providerInstanceId": engine, "modelId": Value::Null }),
            )
        })
        .collect();
    service
        .save_app_settings(json!({ "aiBusinessBindings": bindings }))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn run_translation_attempt(service: &AppService, engine: &str) -> Value {
    let slot = AiBusinessSlot::TranslationCard;
    let started = Instant::now();
    let mut attempts = 0u32;
    let mut last_error = String::new();
    let mut last_code = String::new();

    while attempts < 2 {
        attempts += 1;
        let request = CardTranslationInput {
            text: "Translate the sentence 'Hello, world.' into Simplified Chinese. Reply with the translation only.".to_string(),
            target_language: Some("简体中文".to_string()),
            custom_instructions: None,
            part_id: None,
            record_kind: None,
            persist: Some(false),
        };
        match tokio::time::timeout(
            BUSINESS_TIMEOUT,
            service.ai_orchestration().run_card_translation(request),
        )
        .await
        {
            Ok(Ok(result)) => {
                let chars = result.translated_text.trim().chars().count();
                return json!({
                    "slot": slot.as_str(),
                    "engine": engine,
                    "status": if chars > 0 { "passed" } else { "failed" },
                    "classification": if chars > 0 { "passed" } else { "guarantee_violation" },
                    "code": if chars > 0 { Value::Null } else { json!("empty_output") },
                    "chars": chars,
                    "preview": truncate(&result.translated_text, 120),
                    "elapsedMs": elapsed_ms(started),
                    "attempts": attempts,
                    "retried": attempts > 1,
                    "error": if chars > 0 { Value::Null } else { json!("translation returned empty text") },
                });
            }
            Ok(Err(error)) => {
                last_code = error.code();
                last_error = error.to_string();
            }
            Err(_) => {
                last_code = "timeout".to_string();
                last_error = "timeout".to_string();
            }
        }
        eprintln!("[providers-live] {engine}: translation attempt {attempts} failed: {last_error}");
    }

    json!({
        "slot": slot.as_str(),
        "engine": engine,
        "status": "failed",
        "classification": classify_failure(&last_code),
        "code": last_code,
        "elapsedMs": elapsed_ms(started),
        "attempts": attempts,
        "retried": attempts > 1,
        "error": last_error,
    })
}

async fn run_optimization_attempt(service: &AppService, engine: &str) -> Value {
    let slot = AiBusinessSlot::PromptOptimization;
    let started = Instant::now();
    let mut attempts = 0u32;
    let mut last_error = String::new();
    let mut last_code = String::new();

    while attempts < 2 {
        attempts += 1;
        let request = PromptOptimizationInput {
            text: "Rewrite this into one concise instruction: please help me debug my rust code"
                .to_string(),
            custom_instructions: None,
            context: None,
        };
        match tokio::time::timeout(
            BUSINESS_TIMEOUT,
            service.ai_orchestration().run_prompt_optimization(request),
        )
        .await
        {
            Ok(Ok(result)) => {
                let chars = result.optimized_text.trim().chars().count();
                return json!({
                    "slot": slot.as_str(),
                    "engine": engine,
                    "status": if chars > 0 { "passed" } else { "failed" },
                    "classification": if chars > 0 { "passed" } else { "guarantee_violation" },
                    "code": if chars > 0 { Value::Null } else { json!("empty_output") },
                    "chars": chars,
                    "preview": truncate(&result.optimized_text, 120),
                    "elapsedMs": elapsed_ms(started),
                    "attempts": attempts,
                    "retried": attempts > 1,
                    "error": if chars > 0 { Value::Null } else { json!("prompt optimization returned empty text") },
                });
            }
            Ok(Err(error)) => {
                last_code = error.code();
                last_error = error.to_string();
            }
            Err(_) => {
                last_code = "timeout".to_string();
                last_error = "timeout".to_string();
            }
        }
        eprintln!(
            "[providers-live] {engine}: prompt optimization attempt {attempts} failed: {last_error}"
        );
    }

    json!({
        "slot": slot.as_str(),
        "engine": engine,
        "status": "failed",
        "classification": classify_failure(&last_code),
        "code": last_code,
        "elapsedMs": elapsed_ms(started),
        "attempts": attempts,
        "retried": attempts > 1,
        "error": last_error,
    })
}

// ---------------------------------------------------------------------------
// scratch cleanliness
// ---------------------------------------------------------------------------

/// Counts entries under the two managed scratch roots.
///
/// `ProbeScratchDir` and `ExecutionWorkspace` both remove their directory when the
/// handshake/execution finishes, so anything left here is a real leak.
fn scratch_report(home: &Path, recorder: &mut Recorder) -> Value {
    let probe = entry_count(&home.join("cache").join("probe"));
    let execution = entry_count(&home.join("cache").join("execution-scratch"));
    if probe > 0 {
        recorder.fail(
            "scratch",
            format!("{probe} probe scratch directories were left behind"),
        );
    }
    if execution > 0 {
        recorder.fail(
            "scratch",
            format!("{execution} execution scratch directories were left behind"),
        );
    }
    json!({
        "probeEntries": probe,
        "executionEntries": execution,
        "clean": probe == 0 && execution == 0,
    })
}

fn entry_count(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// external session storage (strictly read-only)
// ---------------------------------------------------------------------------

/// Read-only fingerprint of the host's **real** external session stores.
///
/// `HOME` is deliberately not redirected by this gate, so these are the user's own files.
/// Every read is read-only: SQLite is opened with `SQLITE_OPEN_READ_ONLY`, rollout files
/// are only read, and conversation directories are only listed.
#[derive(Clone, Debug, Default)]
struct ExternalSessions {
    /// `id -> directory` for OpenCode's `session` table.
    opencode_session: BTreeMap<String, String>,
    /// `id -> directory` for OpenCode's `session_v2` table.
    opencode_session_v2: BTreeMap<String, String>,
    /// `relative path -> cwd` for every Codex rollout file.
    codex_rollouts: BTreeMap<String, String>,
    /// Antigravity conversation id -> the store file backing it, across both profile roots.
    antigravity_conversations: BTreeMap<String, PathBuf>,
}

impl ExternalSessions {
    fn capture(config: &VerifyConfig, recorder: &mut Recorder) -> Self {
        let Some(home) = dirs::home_dir() else {
            recorder.fail("external", "could not resolve the host home directory");
            return Self::default();
        };
        let mut snapshot = Self::default();

        if config.selects("opencode") {
            let db = home.join(".local/share/opencode/opencode.db");
            for table in ["session", "session_v2"] {
                match read_opencode_table(&db, table) {
                    Ok(rows) => {
                        if table == "session" {
                            snapshot.opencode_session = rows;
                        } else {
                            snapshot.opencode_session_v2 = rows;
                        }
                    }
                    Err(error) => recorder.fail(
                        "external",
                        format!("could not read OpenCode `{table}` read-only: {error}"),
                    ),
                }
            }
        }

        if config.selects("codex") {
            let root = home.join(".codex/sessions");
            match read_codex_rollouts(&root) {
                Ok(rows) => snapshot.codex_rollouts = rows,
                Err(error) => recorder.fail(
                    "external",
                    format!(
                        "could not read Codex rollouts under {}: {error}",
                        root.display()
                    ),
                ),
            }
        }

        if config.selects("antigravity") {
            for root in [
                home.join(".gemini/antigravity/conversations"),
                home.join(".gemini/antigravity-acp/conversations"),
            ] {
                match read_antigravity_conversations(&root) {
                    Ok(ids) => snapshot.antigravity_conversations.extend(ids),
                    Err(error) => recorder.fail(
                        "external",
                        format!(
                            "could not list Antigravity conversations under {}: {error}",
                            root.display()
                        ),
                    ),
                }
            }
        }

        snapshot
    }

    fn counts(&self) -> Value {
        json!({
            "opencodeSession": self.opencode_session.len(),
            "opencodeSessionV2": self.opencode_session_v2.len(),
            "codexRollouts": self.codex_rollouts.len(),
            "antigravityConversations": self.antigravity_conversations.len(),
        })
    }

    /// Splits everything that appeared since `previous` into "attributable to this run" and
    /// "unrelated concurrent host activity".
    fn residue_since(&self, previous: &Self, sandbox_marker: &str) -> Residue {
        let mut residue = Residue::default();

        for (table, current, before) in [
            (
                "opencode.session",
                &self.opencode_session,
                &previous.opencode_session,
            ),
            (
                "opencode.session_v2",
                &self.opencode_session_v2,
                &previous.opencode_session_v2,
            ),
        ] {
            for (id, directory) in current {
                if before.contains_key(id) {
                    continue;
                }
                let label = format!("{table}:{id} (directory={directory})");
                if directory.contains(sandbox_marker) {
                    residue.ours.push(label);
                } else {
                    residue.foreign.push(label);
                }
            }
        }

        for (path, cwd) in &self.codex_rollouts {
            if previous.codex_rollouts.contains_key(path) {
                continue;
            }
            let label = format!("codex:{path} (cwd={cwd})");
            if cwd.contains(sandbox_marker) {
                residue.ours.push(label);
            } else {
                residue.foreign.push(label);
            }
        }

        for id in self.antigravity_conversations.keys() {
            if previous.antigravity_conversations.contains_key(id) {
                continue;
            }
            residue.antigravity.push(id.clone());
            // Antigravity keeps no working directory next to a conversation id, so the
            // attribution has to come from the store file itself: the trajectory records the
            // probe/execution workspace path, which carries this run's unique sandbox name.
            let path = self
                .antigravity_conversations
                .get(id)
                .cloned()
                .unwrap_or_default();
            if file_contains_marker(&path, sandbox_marker) {
                residue.antigravity_ours.push(id.clone());
            } else {
                residue.foreign.push(format!("antigravity:{id}"));
            }
        }

        residue
    }
}

/// Everything that appeared in the external stores since a previous snapshot.
#[derive(Debug, Default)]
struct Residue {
    /// New OpenCode / Codex entries whose working directory belongs to this run — hard residue.
    ours: Vec<String>,
    /// New entries from unrelated concurrent host activity — reported, never failed.
    foreign: Vec<String>,
    /// Every new Antigravity conversation id.
    antigravity: Vec<String>,
    /// The subset of [`Self::antigravity`] whose store file references this run's sandbox.
    antigravity_ours: Vec<String>,
}

fn read_opencode_table(db: &Path, table: &str) -> Result<BTreeMap<String, String>, String> {
    if !db.exists() {
        return Err(format!("{} does not exist", db.display()));
    }
    let connection = rusqlite::Connection::open_with_flags(
        db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("open read-only: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("busy_timeout: {error}"))?;
    let sql = format!("SELECT id, directory FROM {table}");
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("prepare `{sql}`: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("query `{sql}`: {error}"))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, directory) = row.map_err(|error| format!("row: {error}"))?;
        out.insert(id, directory);
    }
    Ok(out)
}

fn read_codex_rollouts(root: &Path) -> Result<BTreeMap<String, String>, String> {
    if !root.exists() {
        return Err("sessions root does not exist".to_string());
    }
    let mut out = BTreeMap::new();
    collect_codex_rollouts(root, root, &mut out)?;
    Ok(out)
}

fn collect_codex_rollouts(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("read_dir: {error}"))?;
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_codex_rollouts(root, &path, out)?;
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        out.insert(relative, codex_rollout_cwd(&path).unwrap_or_default());
    }
    Ok(())
}

/// Reads the `cwd` recorded in a rollout file's `session_meta` header line.
fn codex_rollout_cwd(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    value
        .get("payload")
        .and_then(|payload| payload.get("cwd"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn read_antigravity_conversations(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    if !root.exists() {
        // A host without that profile root simply has no conversations there.
        return Ok(BTreeMap::new());
    }
    let entries = fs::read_dir(root).map_err(|error| format!("read_dir: {error}"))?;
    let mut out: BTreeMap<String, PathBuf> = BTreeMap::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(id) = antigravity_conversation_id(&name) else {
            continue;
        };
        // Prefer the main store file over its `-shm` / `-wal` siblings for attribution.
        let preferred = root.join(format!("{id}.db"));
        let path = if preferred.exists() {
            preferred
        } else {
            entry.path()
        };
        out.entry(id).or_insert(path);
    }
    Ok(out)
}

fn antigravity_conversation_id(file_name: &str) -> Option<String> {
    for suffix in [".db-shm", ".db-wal", ".db", ".meta", ".json"] {
        if let Some(stripped) = file_name.strip_suffix(suffix) {
            if !stripped.is_empty() {
                return Some(stripped.to_string());
            }
        }
    }
    None
}

/// Read-only substring scan used to attribute an Antigravity conversation to this run.
fn file_contains_marker(path: &Path, marker: &str) -> bool {
    const SCAN_LIMIT: u64 = 32 * 1024 * 1024;
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut reader = BufReader::new(file.take(SCAN_LIMIT));
    let mut buffer = Vec::new();
    if reader.read_to_end(&mut buffer).is_err() {
        return false;
    }
    buffer
        .windows(marker.len())
        .any(|window| window == marker.as_bytes())
}

#[allow(clippy::too_many_arguments)]
fn external_report(
    baseline: &ExternalSessions,
    after_probes: &ExternalSessions,
    after_business: &ExternalSessions,
    sandbox_marker: &str,
    config: &VerifyConfig,
    recorder: &mut Recorder,
) -> Value {
    let probe_residue = after_probes.residue_since(baseline, sandbox_marker);
    let post_probe_residue = after_business.residue_since(after_probes, sandbox_marker);
    let total_residue = after_business.residue_since(baseline, sandbox_marker);

    // 1 · OpenCode / Codex must never gain anything attributable to this run — not from the
    //     probe, not from a business request. This is the ticket's zero-residue guarantee.
    if !total_residue.ours.is_empty() {
        recorder.fail(
            "external",
            format!(
                "外部会话存储新增 {} 条本轮归属的会话：{:?}",
                total_residue.ours.len(),
                total_residue.ours
            ),
        );
    }

    // 2 · Antigravity must never *execute* after its probe: it is capability-gated out of the
    //     stateless class, so any conversation appearing after phase B is a gate breach.
    if !post_probe_residue.antigravity.is_empty() {
        recorder.fail(
            "external",
            format!(
                "探活之后 Antigravity 外部存储仍新增 {} 条会话（它已被门控禁止执行）：{:?}",
                post_probe_residue.antigravity.len(),
                post_probe_residue.antigravity
            ),
        );
    }

    // 3 · The Antigravity *probe* session cannot be deleted: 1.5.25 does not advertise
    //     `sessionCapabilities.delete`, so the model-discovery session it must open is
    //     inherently left behind. Spec #404 user story 13 accepts exactly this and requires
    //     the conversation-sync layer to ignore it. It is therefore reported loudly, not
    //     failed — but only when it is attributable to this run's probe.
    if !probe_residue.antigravity_ours.is_empty() {
        recorder.warn(
            "external",
            format!(
                "Antigravity 探活在外部存储留下 {} 条会话 {:?}：该版本未宣告 session/delete，\
                 探活拉取模型所建的会话按 spec 由会话同步忽略清单兜底，不计入本门禁的零残留范围",
                probe_residue.antigravity_ours.len(),
                probe_residue.antigravity_ours
            ),
        );
    }

    if !total_residue.foreign.is_empty() {
        recorder.warn(
            "external",
            format!(
                "外部会话存储新增 {} 条与本轮无关的会话（宿主并发活动，不判失败）：{:?}",
                total_residue.foreign.len(),
                total_residue.foreign
            ),
        );
    }

    let clean = total_residue.ours.is_empty() && post_probe_residue.antigravity.is_empty();
    let residue = if clean { "none" } else { "present" };

    json!({
        "status": if recorder.failed_in("external") { "failed" } else { "passed" },
        "sandboxMarker": sandbox_marker,
        "providers": config.providers,
        "baseline": baseline.counts(),
        "afterProbes": after_probes.counts(),
        "afterBusiness": after_business.counts(),
        "probeResidue": {
            "ours": probe_residue.ours,
            "foreign": probe_residue.foreign,
            "antigravity": probe_residue.antigravity,
            "antigravityOurs": probe_residue.antigravity_ours,
        },
        "postProbeResidue": {
            "ours": post_probe_residue.ours,
            "foreign": post_probe_residue.foreign,
            "antigravity": post_probe_residue.antigravity,
            "antigravityOurs": post_probe_residue.antigravity_ours,
        },
        "residue": {
            "ours": total_residue.ours,
            "foreign": total_residue.foreign,
            "probeAntigravity": probe_residue.antigravity_ours,
            "postProbeAntigravity": post_probe_residue.antigravity,
            "verdict": residue,
        },
        "clean": clean,
    })
}

fn elapsed_ms(started: Instant) -> u128 {
    started.elapsed().as_millis()
}

fn truncate(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let preview: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

// ---------------------------------------------------------------------------
// phase E · external account import, read-only, 100% zero change (#420)
// ---------------------------------------------------------------------------

/// One read-only fingerprint of a source tree: relative path, kind, byte length, mtime and the
/// SHA-256 of the file contents.
type SourceFingerprint = BTreeMap<String, String>;

/// Files up to this size are hashed end to end.
const FULL_HASH_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Larger files are hashed over their head and tail only, plus their exact length and mtime.
const EDGE_HASH_BYTES: u64 = 1024 * 1024;

fn hash_file(path: &Path, len: u64) -> Result<String, String> {
    use sha2::Digest as _;
    use std::io::{Seek, SeekFrom};

    let mut file =
        fs::File::open(path).map_err(|error| format!("open {}: {error}", path.display()))?;
    let mut hasher = sha2::Sha256::new();
    if len <= FULL_HASH_MAX_BYTES {
        let mut bytes = Vec::with_capacity(len as usize);
        file.read_to_end(&mut bytes)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        hasher.update(&bytes);
    } else {
        let mut head = vec![0_u8; EDGE_HASH_BYTES as usize];
        file.read_exact(&mut head)
            .map_err(|error| format!("read head {}: {error}", path.display()))?;
        hasher.update(&head);
        file.seek(SeekFrom::End(-(EDGE_HASH_BYTES as i64)))
            .map_err(|error| format!("seek tail {}: {error}", path.display()))?;
        let mut tail = vec![0_u8; EDGE_HASH_BYTES as usize];
        file.read_exact(&mut tail)
            .map_err(|error| format!("read tail {}: {error}", path.display()))?;
        hasher.update(&tail);
        hasher.update(len.to_le_bytes());
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn fingerprint_source_root(root: &Path) -> Result<SourceFingerprint, String> {
    let mut fingerprint = SourceFingerprint::new();
    for entry in walkdir::WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(|error| format!("walk {}: {error}", root.display()))?;
        let relative = entry
            .path()
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .to_string_lossy()
            .to_string();
        let metadata = entry
            .metadata()
            .map_err(|error| format!("stat {}: {error}", entry.path().display()))?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let digest = if metadata.is_file() {
            hash_file(entry.path(), metadata.len())?
        } else {
            "-".to_string()
        };
        fingerprint.insert(
            relative,
            format!(
                "{}|{}|{}|{}",
                if metadata.is_dir() { "dir" } else { "file" },
                metadata.len(),
                modified,
                digest
            ),
        );
    }
    Ok(fingerprint)
}

/// Real read-only scan + envelope preview of an external account store, asserting the source
/// directory gained **no change attributable to the import**.
///
/// A plain before/after diff is not enough on a live host: an external tool that is *running*
/// keeps rewriting its own logs, SQLite `-shm` files and account snapshots, so a naive diff
/// would attribute that ambient churn to us. One control window of the same shape therefore
/// runs immediately before the import window, and everything that moved in the control window
/// is ambient churn.
///
/// The verdict is deliberately three-valued:
///
/// * `passed` — nothing outside the ambient churn set moved during the import window.
/// * `failed` — something moved during the import window while the control window was quiet,
///   so the change is attributable to this process.
/// * `inconclusive` — something moved during the import window, but the control window was
///   itself churning, so the whole-directory 100% zero-change assertion **cannot be made
///   honestly** on this host. This is reported loudly and never reported as a pass.
///
/// A machine with no external store skips cleanly: the absence of a third-party directory is a
/// normal state, not a gate failure.
async fn import_readonly_phase(service: &ProviderService, recorder: &mut Recorder) -> Value {
    const IMPORT_ADAPTER_ID: &str = "cockpit_tools";
    let probed = match service.probe_import_root(IMPORT_ADAPTER_ID, None) {
        Ok(probed) => probed,
        Err(error) => {
            recorder.fail("import", format!("adapter probe failed: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };
    let Some(root) = probed.root.clone() else {
        return json!({
            "status": "skipped",
            "reason": "no external account data directory on this host",
            "root": Value::Null,
        });
    };

    let fingerprint = |recorder: &mut Recorder| match fingerprint_source_root(&root) {
        Ok(value) => Some(value),
        Err(error) => {
            recorder.fail(
                "import",
                format!("could not fingerprint {}: {error}", root.display()),
            );
            None
        }
    };

    let (Some(control_before), Some(control_after), Some(before)) = (
        fingerprint(recorder),
        fingerprint(recorder),
        fingerprint(recorder),
    ) else {
        return json!({
            "status": "failed",
            "root": root.display().to_string(),
            "error": "source fingerprint failed",
        });
    };

    let preview = match service
        .preview_account_import(IMPORT_ADAPTER_ID, None)
        .await
    {
        Ok((_root, preview)) => preview,
        Err(error) => {
            recorder.fail("import", format!("read-only preview failed: {error}"));
            return json!({
                "status": "failed",
                "root": root.display().to_string(),
                "error": error.to_string(),
            });
        }
    };

    let Some(after) = fingerprint(recorder) else {
        return json!({
            "status": "failed",
            "root": root.display().to_string(),
            "error": "source re-fingerprint failed",
        });
    };

    let ambient = changed_entries(&control_before, &control_after);
    let ambient_set = ambient
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let import_diff = changed_entries(&before, &after);
    let attributable: Vec<String> = import_diff
        .iter()
        .filter(|entry| !ambient_set.contains(*entry))
        .cloned()
        .collect();
    let added: Vec<String> = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .cloned()
        .collect();
    let removed: Vec<String> = before
        .keys()
        .filter(|path| !after.contains_key(*path))
        .cloned()
        .collect();

    let control_clean = ambient.is_empty();
    let zero_change = attributable.is_empty() && added.is_empty() && removed.is_empty();

    let status = if zero_change {
        "passed"
    } else if control_clean {
        recorder.fail(
            "import",
            format!(
                "the read-only import changed {} source entries while the control window was quiet: {}",
                attributable.len() + added.len() + removed.len(),
                attributable.join(", ")
            ),
        );
        "failed"
    } else {
        recorder.warn(
            "import",
            format!(
                "the source directory is under concurrent external write ({} entries moved in the control window); {} entr{} moved during the import window outside that set ({}), so a whole-directory 100% zero-change assertion cannot be made honestly on this host",
                ambient.len(),
                attributable.len(),
                if attributable.len() == 1 { "y" } else { "ies" },
                attributable.join(", ")
            ),
        );
        "inconclusive"
    };

    // Every discovered account must be accounted for: either classifiable, or explicitly
    // unreadable with a reason. A silent drop would be indistinguishable from "no accounts".
    for entry in &preview.unreadable {
        if entry.reason.trim().is_empty() {
            recorder.fail(
                "import",
                format!(
                    "unreadable external account '{}' carries no reason",
                    entry.account_identifier.as_deref().unwrap_or("—")
                ),
            );
        }
    }

    let index_files = account_index_files(&root);
    if index_files > 0 && preview.items.is_empty() && preview.unreadable.is_empty() {
        recorder.warn(
            "import",
            format!(
                "the source root exposes {index_files} account index/directory entries but this build classified 0 candidates and 0 unreadable accounts: the inferred on-disk schema does not match this host's real store"
            ),
        );
    }

    json!({
        "status": status,
        "root": root.display().to_string(),
        "rootOrigin": probed.origin,
        "entriesFingerprinted": before.len(),
        "changedEntries": attributable,
        "addedEntries": added,
        "removedEntries": removed,
        "ambientChurn": ambient,
        "ambientChurnEntries": ambient.len(),
        "controlWindowClean": control_clean,
        "importWindowChanged": import_diff.len(),
        "zeroChange": zero_change,
        "indexFilesPresent": index_files,
        "newCount": preview.new_count,
        "refreshableCount": preview.refreshable_count,
        "alreadyUpToDateCount": preview.already_up_to_date_count,
        "conflictCount": preview.conflict_count,
        "unreadableCount": preview.unreadable.len(),
        "items": preview.items.iter().map(|item| json!({
            "instanceId": item.instance_id.as_str(),
            "engine": item.driver.as_str(),
            "sourceKind": item.source_kind.as_str(),
            "status": format!("{:?}", item.status),
        })).collect::<Vec<_>>(),
        "caveat": "the external on-disk schema is inferred from the ticket's filenames plus tolerant multi-alias parsing; no real store validated it",
    })
}

/// Entries whose fingerprint differs between two snapshots, plus entries that appeared or
/// vanished (marked so the caller can tell a modification from a creation).
fn changed_entries(before: &SourceFingerprint, after: &SourceFingerprint) -> Vec<String> {
    let mut changed: Vec<String> = after
        .iter()
        .filter(|(path, value)| before.get(*path) != Some(*value))
        .map(|(path, _)| path.clone())
        .collect();
    changed.extend(
        before
            .keys()
            .filter(|path| !after.contains_key(*path))
            .map(|path| format!("{path} (removed)")),
    );
    changed
}

/// Counts the account index files / directories a source root exposes at its top level.
///
/// This is what makes "the build found nothing" distinguishable from "the store has no
/// accounts": a root full of `*_accounts.*` indexes that yields zero candidates is a schema
/// mismatch, not an empty machine.
fn account_index_files(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            (name.contains("accounts") || name == "accounts")
                && (name.ends_with(".json") || name.ends_with(".sqlite") || entry.path().is_dir())
        })
        .count()
}

// ---------------------------------------------------------------------------
// phase F · managed AuthOverlay single-level symlinks + zero-residue handshake
// ---------------------------------------------------------------------------

/// Builds a managed `AuthOverlay` account over **temporary** anchor directories, materializes
/// the Shadow Home and asserts every projected entry is a single-level symlink back at the
/// shared home, that the shared home gained nothing, and that the real host session stores
/// gained nothing attributable to this run.
async fn auth_overlay_phase(
    service: &ProviderService,
    home: &Path,
    config: &VerifyConfig,
    sandbox_marker: &str,
    recorder: &mut Recorder,
) -> Value {
    let anchors_root = home.join("managed-anchors");
    let shared = anchors_root.join("codex-shared");
    let shadow = anchors_root.join("codex-overlay");
    for directory in [&shared, &shadow] {
        if let Err(error) = fs::create_dir_all(directory) {
            recorder.fail(
                "auth-overlay",
                format!("could not create {}: {error}", directory.display()),
            );
            return json!({ "status": "failed", "error": error.to_string() });
        }
    }
    // A shared entry that must survive untouched, plus a private credential marker.
    if let Err(error) = fs::create_dir_all(shared.join("sessions")) {
        recorder.fail("auth-overlay", format!("seed sessions: {error}"));
    }
    if let Err(error) = fs::write(shared.join("sessions").join("keep.jsonl"), b"{}\n") {
        recorder.fail("auth-overlay", format!("seed rollout marker: {error}"));
    }

    let instance_id = match ProviderInstanceId::parse("codex-overlay-verify") {
        Ok(id) => id,
        Err(error) => {
            recorder.fail("auth-overlay", format!("invalid instance id: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };
    let mut instance_config = agent_contracts::ProviderInstanceConfig::new(
        instance_id.clone(),
        agent_contracts::DriverKind::Codex,
    );
    instance_config.display_name = Some("Codex managed overlay (verify)".to_string());
    instance_config.storage_layout = agent_contracts::StorageLayout::AuthOverlay;
    instance_config.shared_home_dir =
        agent_contracts::PortablePath::parse(shared.to_string_lossy().as_ref()).ok();
    instance_config.isolated_dir =
        agent_contracts::PortablePath::parse(shadow.to_string_lossy().as_ref()).ok();

    let layout = agent_engine::drivers::codex::resolve_codex_home_layout(&instance_config, home);
    if layout.mode != agent_engine::drivers::codex::CodexHomeMode::AuthOverlay {
        recorder.fail(
            "auth-overlay",
            format!("layout resolved to {:?}, expected AuthOverlay", layout.mode),
        );
        return json!({ "status": "failed", "error": "layout is not AuthOverlay" });
    }
    if let Err(error) = agent_engine::drivers::codex::materialize_codex_shadow_home(&layout) {
        recorder.fail(
            "auth-overlay",
            format!("shadow home materialization failed: {error}"),
        );
        return json!({ "status": "failed", "error": error.to_string() });
    }

    // Single-level projection: every shadow entry must be a symlink whose own target is a real
    // path inside the shared home (never a symlink to another symlink), and no private
    // credential may be linked.
    let mut projected: Vec<String> = Vec::new();
    let mut violations: Vec<String> = Vec::new();
    let entries = match fs::read_dir(&shadow) {
        Ok(entries) => entries,
        Err(error) => {
            recorder.fail("auth-overlay", format!("read shadow home: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let link = match fs::read_link(&path) {
            Ok(link) => link,
            Err(_) => {
                // Private credentials (`auth.json` and friends) must stay real files; anything
                // else that is not a symlink is a projection violation.
                if !["auth.json", "auth.lock", "models_cache.json"].contains(&name.as_str()) {
                    violations.push(format!("{name} is not a symlink"));
                }
                continue;
            }
        };
        if ["auth.json", "auth.lock", "models_cache.json"].contains(&name.as_str()) {
            violations.push(format!("private entry {name} was projected as a symlink"));
            continue;
        }
        let target = if link.is_absolute() {
            link.clone()
        } else {
            shadow.join(&link)
        };
        if fs::symlink_metadata(&target)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(false)
        {
            violations.push(format!("{name} is a multi-level symlink"));
            continue;
        }
        if !target.starts_with(&shared) {
            violations.push(format!("{name} points outside the shared home"));
            continue;
        }
        projected.push(name);
    }
    if projected.is_empty() {
        violations.push("no shared entry was projected into the shadow home".to_string());
    }
    for violation in &violations {
        recorder.fail("auth-overlay", violation.clone());
    }

    // The shared home must keep exactly what it had: an overlay that wrote back into the
    // vendor directory would be a data-integrity bug, not a layout choice.
    let shared_marker = shared.join("sessions").join("keep.jsonl");
    if fs::read(&shared_marker)
        .map(|bytes| bytes != b"{}\n")
        .unwrap_or(true)
    {
        recorder.fail(
            "auth-overlay",
            "the shared home's seeded rollout was modified or removed",
        );
    }

    // Real-machine handshake connectivity, only when Codex is part of this run.
    let before = ExternalSessions::capture(config, recorder);
    let handshake = if config.selects("codex") {
        match service.create_instance(instance_config.clone(), None).await {
            Ok(_) => match service.handshake_capabilities(&instance_id).await {
                Ok(snapshot) => json!({
                    "status": "passed",
                    "state": format!("{:?}", snapshot.state),
                    "probedVersion": snapshot.probed_version,
                    "probeState": probe_state_code(snapshot.capabilities.probe_state),
                }),
                Err(error) => {
                    recorder.fail(
                        "auth-overlay",
                        format!("managed overlay handshake failed: {error}"),
                    );
                    json!({ "status": "failed", "error": error.to_string() })
                }
            },
            Err(error) => {
                recorder.fail(
                    "auth-overlay",
                    format!("could not create the managed overlay instance: {error}"),
                );
                json!({ "status": "failed", "error": error.to_string() })
            }
        }
    } else {
        json!({
            "status": "skipped",
            "reason": "codex is not part of this run; the handshake needs the real host runtime",
        })
    };
    let after = ExternalSessions::capture(config, recorder);
    let residue = after.residue_since(&before, sandbox_marker);
    if !residue.ours.is_empty() {
        recorder.fail(
            "auth-overlay",
            format!(
                "managed overlay handshake left {} host session(s): {}",
                residue.ours.len(),
                residue.ours.join(", ")
            ),
        );
    }

    let status = if violations.is_empty()
        && residue.ours.is_empty()
        && handshake["status"] != json!("failed")
    {
        "passed"
    } else {
        "failed"
    };
    json!({
        "status": status,
        "sharedHome": shared.display().to_string(),
        "shadowHome": shadow.display().to_string(),
        "projectedEntries": projected,
        "violations": violations,
        "handshake": handshake,
        "hostResidue": residue.ours,
    })
}

// ---------------------------------------------------------------------------
// phase G · Antigravity ManualOnly quota policy, zero automatic triggers
// ---------------------------------------------------------------------------

/// Adapter double that counts every quota read reaching the seam.
///
/// Registering it for every driver present in the sandbox makes "the automatic flow performed
/// exactly zero upstream reads for Antigravity" a measured fact rather than an inference.
struct CountingQuotaAdapter {
    driver: agent_contracts::DriverKind,
    calls: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl agent_contracts::ProviderAdapter for CountingQuotaAdapter {
    fn driver_kind(&self) -> agent_contracts::DriverKind {
        self.driver.clone()
    }

    async fn capabilities(
        &self,
        _config: &agent_contracts::ProviderInstanceConfig,
    ) -> Result<agent_contracts::ProviderCapabilities, agent_contracts::error::ProviderError> {
        Ok(agent_contracts::ProviderCapabilities::default())
    }

    async fn probe_status(
        &self,
        _config: &agent_contracts::ProviderInstanceConfig,
        _mode: agent_contracts::ProbeMode,
    ) -> Result<ProviderStatusSnapshot, agent_contracts::error::ProviderError> {
        Err(agent_contracts::error::ProviderError::RuntimeUnavailable {
            message: "counting quota double never probes".to_string(),
        })
    }

    async fn discover_models(
        &self,
        _config: &agent_contracts::ProviderInstanceConfig,
    ) -> Result<Vec<agent_contracts::ModelDescriptor>, agent_contracts::error::ProviderError> {
        Ok(Vec::new())
    }

    async fn read_usage_limits(
        &self,
        _config: &agent_contracts::ProviderInstanceConfig,
        _permit: agent_contracts::UsageReadPermit,
    ) -> Result<Option<agent_contracts::UsageLimitsSnapshot>, agent_contracts::error::ProviderError>
    {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }

    async fn open_session(
        &self,
        _input: agent_contracts::OpenSessionRequest,
    ) -> Result<Box<dyn agent_contracts::ProviderSession>, agent_contracts::error::ProviderError>
    {
        Err(agent_contracts::error::ProviderError::RuntimeUnavailable {
            message: "counting quota double never opens a session".to_string(),
        })
    }
}

/// Asserts the anti-risk guard: an automatic quota flow must perform **zero** reads for a
/// `ManualOnly` account, while the explicit manual trigger is the only path that reaches the
/// seam.
async fn manual_only_phase(service: &ProviderService, recorder: &mut Recorder) -> Value {
    use agent_contracts::{refresh_policy_for, RefreshPolicy, UsageRefreshTrigger};

    let records = match service.list_instances().await {
        Ok(records) => records,
        Err(error) => {
            recorder.fail("manual-only", format!("could not list instances: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };

    let mut drivers: Vec<agent_contracts::DriverKind> = Vec::new();
    for record in &records {
        if !drivers.contains(&record.config.driver) {
            drivers.push(record.config.driver.clone());
        }
    }
    let counters: BTreeMap<String, Arc<AtomicUsize>> = drivers
        .iter()
        .map(|driver| (driver.as_str().to_string(), Arc::new(AtomicUsize::new(0))))
        .collect();
    for driver in &drivers {
        let calls = counters
            .get(driver.as_str())
            .cloned()
            .unwrap_or_else(|| Arc::new(AtomicUsize::new(0)));
        service.register_adapter(Arc::new(CountingQuotaAdapter {
            driver: driver.clone(),
            calls,
        }));
    }

    let antigravity = ProviderInstanceId::parse("antigravity");
    let mut problems: Vec<String> = Vec::new();

    if refresh_policy_for(&agent_contracts::DriverKind::Antigravity) != RefreshPolicy::ManualOnly {
        problems.push("Antigravity is no longer bound to RefreshPolicy::ManualOnly".to_string());
    }
    if UsageRefreshTrigger::Auto.allows(&agent_contracts::DriverKind::Antigravity) {
        problems.push("UsageRefreshTrigger::Auto is allowed for Antigravity".to_string());
    }
    if !UsageRefreshTrigger::Manual.allows(&agent_contracts::DriverKind::Antigravity) {
        problems.push("UsageRefreshTrigger::Manual is refused for Antigravity".to_string());
    }

    let auto = match service.refresh_usage_sources_auto(None).await {
        Ok(report) => report,
        Err(error) => {
            recorder.fail("manual-only", format!("automatic refresh failed: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };

    let antigravity_calls = counters
        .get("antigravity")
        .map(|calls| calls.load(Ordering::SeqCst))
        .unwrap_or(0);
    if antigravity_calls != 0 {
        problems.push(format!(
            "the automatic flow reached the Antigravity quota seam {antigravity_calls} time(s)"
        ));
    }
    if let Ok(id) = &antigravity {
        if !auto
            .skipped_manual_only
            .iter()
            .any(|item| item == id.as_str())
        {
            problems.push(
                "the automatic refresh did not list antigravity under skipped_manual_only"
                    .to_string(),
            );
        }
        if auto.refreshed.iter().any(|item| item == id.as_str()) {
            problems.push("the automatic refresh refreshed antigravity".to_string());
        }
    }
    for problem in &problems {
        recorder.fail("manual-only", problem.clone());
    }

    // The explicit per-account trigger is the single path that may read: prove it still does.
    let manual_calls: i64 = match &antigravity {
        Ok(id) => match service
            .refresh_usage_source(id, UsageRefreshTrigger::Manual)
            .await
        {
            Ok(_) => counters
                .get("antigravity")
                .map(|calls| calls.load(Ordering::SeqCst) as i64)
                .unwrap_or(0),
            Err(error) => {
                problems.push(format!("the explicit manual refresh failed: {error}"));
                -1
            }
        },
        Err(error) => {
            problems.push(format!("invalid antigravity instance id: {error}"));
            -1
        }
    };
    if manual_calls == 0 {
        problems.push(
            "the explicit manual refresh performed zero reads: the guarded path is unreachable"
                .to_string(),
        );
    }

    json!({
        "status": if problems.is_empty() { "passed" } else { "failed" },
        "policy": "manual_only",
        "automaticReads": antigravity_calls,
        "manualReads": manual_calls,
        "autoReport": {
            "refreshed": auto.refreshed,
            "skippedManualOnly": auto.skipped_manual_only,
            "skippedCooldown": auto.skipped_cooldown,
            "failed": auto.failed,
        },
        "problems": problems,
        "caveat": "Antigravity's production usage reader is not wired, so the adapter seam answers None; what is asserted here is the guard, not real quota data",
    })
}
