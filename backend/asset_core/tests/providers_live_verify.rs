//! Real-host acceptance gate for `pnpm providers:verify-live` (issue 388).
//!
//! Three phases, all against the real host:
//!
//! * **A · official CDN marketplace** — a live fetch of the official ACP registry that
//!   asserts a long-tail catalog (`>= 20` entries) and that every brand icon came from
//!   the trusted CDN host.
//! * **B · golden triangle handshake** — `opencode` (ACP), `antigravity` (Homebrew
//!   `agy acp`) and `codex` (`app-server`) are probed through `ProviderService::probe_active`
//!   and must reach `Ready` with a non-empty dynamic model list. `claude` is verified too
//!   when the host has it.
//! * **C · single-environment business end-to-end** — the *real* business entry points
//!   (`AppService::translate_conversation_card` / `AppService::optimize_prompt`) run one
//!   minimal request each on the `NativePrimary` default instances, and the managed
//!   scratch roots must be empty afterwards.
//!
//! Non-destructive by construction: the whole run lives inside a throw-away
//! `ASSETIWEAVE_HOME` (`tempfile`), so the user's `~/.assetiweave/control_plane.sqlite`,
//! the business session database and the managed cache are never touched. Engine login
//! state (`~/.codex`, `~/.claude`, `~/.gemini`, `~/.config/opencode`) is deliberately
//! **not** redirected — a handshake without the host's real login state cannot succeed,
//! so `HOME` stays exactly as it is.
//!
//! CI never runs it: `#[ignore]` keeps it out of the default run and
//! `ASSETIWEAVE_PROVIDERS_LIVE_VERIFY=1` must be set explicitly.
//!
//! ```text
//! ASSETIWEAVE_PROVIDERS_LIVE_VERIFY=1 \
//!   CARGO_TARGET_DIR=... cargo test -p asset_core --test providers_live_verify \
//!   -- --ignored --nocapture
//! ```
//!
//! The structured summary is printed between `ASSETIWEAVE_VERIFY_REPORT_BEGIN` and
//! `ASSETIWEAVE_VERIFY_REPORT_END` so `scripts/verify-providers-live.mjs` can render the
//! human-readable report and aggregate the exit code.

#![cfg(all(unix, not(target_os = "windows")))]

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use agent_contracts::{ProviderHealthState, ProviderInstanceId, ProviderStatusSnapshot};
use agent_providers::{
    bootstrap_control_plane, ControlPlanePaths, PathAnchors, ProviderService,
    ProviderServiceOptions, ACP_REGISTRY_SOURCE, ACP_TRUSTED_ICON_PREFIX,
};
use asset_core::application::conversations::card_translation::{
    ConversationTranslationProvider, ConversationTranslationRequest, PromptOptimizationRequest,
};
use asset_core::application::AppService;
use asset_core::infrastructure::runtime::RuntimeRole;
use serde_json::{json, Value};

/// The golden triangle the gate always verifies unless `--provider` narrows it.
const GOLDEN_TRIANGLE: [&str; 3] = ["opencode", "antigravity", "codex"];

/// Optional engine verified only when the host has it installed.
const OPTIONAL_ENGINES: [&str; 1] = ["claude"];

/// Engines that speak their own native protocol (not ACP). Phase C prefers them for prompt
/// optimization so both transports are covered by a real request.
const NATIVE_ENGINES: [&str; 2] = ["codex", "claude"];

/// Lower bound for the live official CDN catalog.
///
/// The upstream document carried 46 entries on 2026-12-07 and drifts over time, so this is
/// a structural lower bound rather than an equality assertion.
const MIN_MARKET_ENTRIES: usize = 20;

/// Engines whose handshake reports a real CLI version. `opencode` (generic ACP) and
/// `antigravity` (`agy`) do not report one today; that is annotated instead of failed.
const VERSION_REQUIRED: [&str; 2] = ["codex", "claude"];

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

    let business = if config.skip_business {
        json!({ "status": "skipped", "reason": "--skip-ai" })
    } else {
        business_phase(&home, &bootstrap, &config.providers, &mut recorder).await
    };

    let scratch = scratch_report(&home, &mut recorder);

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
        "business": business,
        "scratch": scratch,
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
        "business": { "status": "skipped", "reason": "aborted" },
        "scratch": { "probeEntries": 0, "executionEntries": 0 },
        "failures": [],
        "warnings": [],
    })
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
        "status": if recorder.failures.iter().any(|line| line.starts_with("market:")) { "failed" } else { "passed" },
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
// phase B · golden triangle handshake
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
                format!("unknown provider '{provider}'; expected opencode / antigravity / codex / claude"),
            );
            continue;
        }
        let Ok(instance) = ProviderInstanceId::parse(provider) else {
            recorder.fail("engine", format!("'{provider}' is not a valid instance id"));
            continue;
        };
        if !seeded.iter().any(|id| id == provider) {
            recorder.fail(
                "engine",
                format!("no default instance was seeded for '{provider}' (seeded: {seeded:?})"),
            );
            entries.push(json!({
                "id": provider,
                "status": "failed",
                "error": "instance not seeded",
            }));
            continue;
        }

        let started = Instant::now();
        let (outcome, attempts, retry_reason) = probe_with_retry(service, &instance).await;
        let elapsed = elapsed_ms(started);

        match outcome {
            Ok(snapshot) => {
                let ready = snapshot.state == ProviderHealthState::Ready;
                let models = snapshot.models.len();
                let version = snapshot
                    .version
                    .clone()
                    .filter(|value| !value.trim().is_empty());
                let version_required = VERSION_REQUIRED.contains(&provider.as_str());
                let version_note = if version.is_none() {
                    if version_required {
                        recorder.fail(
                            "engine",
                            format!("{provider}: the handshake reported no version"),
                        );
                        Some("handshake reported no version".to_string())
                    } else {
                        Some("该引擎不在握手中回报版本（已知情况，不判失败）".to_string())
                    }
                } else {
                    None
                };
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
                entries.push(engine_entry(
                    provider,
                    ready && models > 0 && (!version_required || version.is_some()),
                    &snapshot,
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

fn engine_entry(
    provider: &str,
    passed: bool,
    snapshot: &ProviderStatusSnapshot,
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
        "models": snapshot.models.len(),
        "modelSample": snapshot.models.iter().take(3).map(|model| model.slug.clone()).collect::<Vec<_>>(),
        "authStatus": format!("{:?}", snapshot.auth_status).to_lowercase(),
        "message": snapshot.message,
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
// phase C · business end-to-end
// ---------------------------------------------------------------------------

async fn business_phase(
    home: &Path,
    bootstrap: &agent_providers::ControlPlaneBootstrap,
    providers: &[String],
    recorder: &mut Recorder,
) -> Value {
    let started = Instant::now();
    let db_path = home.join("app.sqlite");
    let runtime = match AppService::bootstrap_runtime(db_path.clone(), RuntimeRole::OneShot).await {
        Ok(runtime) => runtime,
        Err(error) => {
            recorder.fail("business", format!("app runtime bootstrap failed: {error}"));
            return json!({ "status": "failed", "error": error.to_string() });
        }
    };
    runtime.replace_execution_port(bootstrap.execution_bridge.clone());
    let service = AppService::from_runtime(&runtime);

    let acp_engine = "opencode";
    // Cover both transports: ACP (`opencode acp`) for the translation card, and a *native*
    // protocol engine (`codex app-server` / `claude` stream-json) for prompt optimization.
    let native_candidates: Vec<&str> = NATIVE_ENGINES
        .iter()
        .copied()
        .filter(|engine| providers.iter().any(|id| id == engine))
        .collect();

    let translation = run_translation(&service, acp_engine, recorder).await;

    let mut native_attempts: Vec<Value> = Vec::new();
    let mut optimization = Value::Null;
    if native_candidates.is_empty() {
        // `--provider opencode` (or any ACP-only selection) cannot cover a native engine;
        // the ACP path is then used for both requests and the report says so.
        optimization = run_optimization(&service, acp_engine, recorder).await;
    } else {
        for engine in &native_candidates {
            let (value, passed) = run_optimization_attempt(&service, engine).await;
            native_attempts.push(value.clone());
            if passed {
                optimization = value;
                break;
            }
        }
        if optimization.is_null() {
            let reasons = native_attempts
                .iter()
                .map(|attempt| {
                    format!(
                        "{}: {}",
                        attempt["engine"].as_str().unwrap_or("?"),
                        attempt["error"].as_str().unwrap_or("unknown error")
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            // The native engines are installed and handshake-clean, but their upstream
            // transport is what it is (a gateway that cannot be reached, a host broker that
            // rejects the turn). That is an environment verdict, not a code verdict, so the
            // gate degrades to the ACP path and records the gap instead of faking a pass.
            optimization = run_optimization(&service, acp_engine, recorder).await;
            optimization["nativeFallback"] = json!({
                "from": native_candidates,
                "reasons": native_attempts,
            });
            let message = format!("原生协议路径未覆盖：{reasons}；已回退到 ACP 引擎 {acp_engine}");
            if require_native() {
                recorder.fail("business", message);
            } else {
                recorder.warn("business", message);
            }
        }
    }

    let status = if recorder
        .failures
        .iter()
        .any(|line| line.starts_with("business:"))
    {
        "failed"
    } else {
        "passed"
    };
    json!({
        "status": status,
        "databasePath": db_path.display().to_string(),
        "translation": translation,
        "optimization": optimization,
        "nativeCandidates": native_candidates,
        "nativeAttempts": native_attempts,
        "elapsedMs": elapsed_ms(started),
    })
}

/// `ASSETIWEAVE_VERIFY_REQUIRE_NATIVE=1` turns the ACP fallback into a hard failure, so a
/// maintainer on a fully wired machine can demand real native-protocol coverage.
fn require_native() -> bool {
    env_flag("ASSETIWEAVE_VERIFY_REQUIRE_NATIVE")
}

/// Points all four AI business slots at `engine` (#407).
///
/// The business chains read their binding from app settings; the request itself no longer
/// carries an agent id, so the live gate must bind explicitly. #408 upgrades this to assert
/// the capability gate rather than just exercising one engine.
async fn bind_all_slots(service: &AppService, engine: &str) -> Result<(), String> {
    let bindings: serde_json::Map<String, Value> = agent_contracts::AiBusinessSlot::ALL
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

async fn run_translation(service: &AppService, agent_id: &str, recorder: &mut Recorder) -> Value {
    let started = Instant::now();
    if let Err(error) = bind_all_slots(service, agent_id).await {
        recorder.fail("business", format!("binding save failed: {error}"));
        return json!({ "status": "failed", "engine": agent_id, "error": error });
    }
    let request = ConversationTranslationRequest {
        provider: ConversationTranslationProvider::Cli,
        prompt: "Translate the sentence 'Hello, world.' into Simplified Chinese. Reply with the translation only.".to_string(),
    };
    match tokio::time::timeout(
        BUSINESS_TIMEOUT,
        service.translate_conversation_card(request),
    )
    .await
    {
        Ok(Ok(result)) => {
            let chars = result.translated_text.trim().chars().count();
            if chars == 0 {
                recorder.fail("business", "translation returned empty text");
            }
            json!({
                "status": if chars > 0 { "passed" } else { "failed" },
                "engine": agent_id,
                "chars": chars,
                "preview": truncate(&result.translated_text, 120),
                "elapsedMs": elapsed_ms(started),
            })
        }
        Ok(Err(error)) => {
            recorder.fail("business", format!("translation failed: {error}"));
            json!({
                "status": "failed",
                "engine": agent_id,
                "elapsedMs": elapsed_ms(started),
                "error": error.to_string(),
            })
        }
        Err(_) => {
            recorder.fail("business", "translation timed out");
            json!({ "status": "failed", "engine": agent_id, "error": "timeout" })
        }
    }
}

async fn run_optimization(service: &AppService, agent_id: &str, recorder: &mut Recorder) -> Value {
    let (value, passed) = run_optimization_attempt(service, agent_id).await;
    if !passed {
        recorder.fail(
            "business",
            format!(
                "prompt optimization failed on {agent_id}: {}",
                value["error"].as_str().unwrap_or("unknown error")
            ),
        );
    }
    value
}

/// One optimization request on one engine, with at most one retry.
///
/// The native protocol path carries the same known upstream transient as the probe, so a
/// single retry is allowed — and always reported as `retried: true`.
async fn run_optimization_attempt(service: &AppService, agent_id: &str) -> (Value, bool) {
    let started = Instant::now();
    let mut retried = false;
    let mut attempts = 0u32;
    let mut last_error = String::new();

    while attempts < 2 {
        attempts += 1;
        if let Err(error) = bind_all_slots(service, agent_id).await {
            return (
                json!({ "status": "failed", "engine": agent_id, "error": error }),
                false,
            );
        }
        let request = PromptOptimizationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "Rewrite this into one concise instruction: please help me debug my rust code"
                .to_string(),
        };
        match tokio::time::timeout(BUSINESS_TIMEOUT, service.optimize_prompt(request)).await {
            Ok(Ok(result)) => {
                let chars = result.optimized_text.trim().chars().count();
                return (
                    json!({
                        "status": if chars > 0 { "passed" } else { "failed" },
                        "engine": agent_id,
                        "chars": chars,
                        "preview": truncate(&result.optimized_text, 120),
                        "elapsedMs": elapsed_ms(started),
                        "attempts": attempts,
                        "retried": retried,
                    }),
                    chars > 0,
                );
            }
            Ok(Err(error)) => last_error = error.to_string(),
            Err(_) => last_error = "timeout".to_string(),
        }
        if attempts == 1 {
            retried = true;
            eprintln!(
                "[providers-live] {agent_id}: prompt optimization retried once after: {last_error}"
            );
        }
    }

    (
        json!({
            "status": "failed",
            "engine": agent_id,
            "elapsedMs": elapsed_ms(started),
            "attempts": attempts,
            "retried": retried,
            "error": last_error,
        }),
        false,
    )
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
