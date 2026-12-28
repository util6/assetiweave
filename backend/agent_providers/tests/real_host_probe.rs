#![allow(clippy::disallowed_methods)]
//! Real-host acceptance probe for the four local engines (Issue #385).
//!
//! This test is deliberately **not** a mock: it boots the real control plane with the real
//! first-party adapters and asks every default instance to complete an active handshake
//! against the CLIs installed on this machine.
//!
//! CI never runs it. Two gates protect CI: `#[ignore]` keeps it out of the default run, and
//! the `ASSETIWEAVE_REAL_HOST_PROBE=1` environment variable must be set explicitly.
//!
//! ```text
//! CARGO_TARGET_DIR=... cargo test -p agent_providers --test real_host_probe -- --ignored --nocapture
//! ```

#![cfg(all(unix, not(target_os = "windows")))]

use std::time::Instant;

use agent_contracts::{
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionPort, AgentExecutionPurpose,
    AgentExecutionRequest, AgentExecutionTarget, ExecutionCancellation, ProviderHealthState,
    ProviderInstanceId,
};
use agent_providers::{
    bootstrap_control_plane, ControlPlanePaths, PathAnchors, ProviderServiceOptions,
};

/// Engines that must be provisioned on a developer machine with the four CLIs installed.
const EXPECTED_ENGINES: [&str; 4] = ["claude", "codex", "antigravity", "opencode"];

fn real_host_probe_enabled() -> bool {
    std::env::var("ASSETIWEAVE_REAL_HOST_PROBE")
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

#[tokio::test]
#[ignore = "requires locally installed and signed-in provider CLIs"]
async fn every_locally_installed_engine_reaches_ready_with_models() {
    if !real_host_probe_enabled() {
        eprintln!("ASSETIWEAVE_REAL_HOST_PROBE is not 1; skipping the real-host probe");
        return;
    }

    let sandbox = tempfile::tempdir().expect("sandbox root");
    let paths = ControlPlanePaths::rooted_at(sandbox.path().join("home"));
    let bootstrap = bootstrap_control_plane(
        ProviderServiceOptions {
            paths: Some(paths.clone()),
            anchors: Some(PathAnchors::current()),
            manifest_cache_path: Some(sandbox.path().join("no-manifest-cache.json")),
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
    .expect("control plane boots against the real host");

    let instances = bootstrap
        .service
        .list_instances()
        .await
        .expect("instances list");
    let seeded: Vec<String> = instances
        .iter()
        .map(|record| record.config.instance_id.to_string())
        .collect();
    eprintln!("seeded default instances: {seeded:?}");
    let runtimes = bootstrap.service.list_runtimes().await.expect("runtimes");
    for runtime in &runtimes {
        eprintln!(
            "runtime {}: source={:?} binary={:?} args={:?}",
            runtime.driver, runtime.source, runtime.binary_path, runtime.launch_args
        );
    }
    for engine in EXPECTED_ENGINES {
        assert!(
            seeded.iter().any(|id| id == engine),
            "expected a default instance for '{engine}', got {seeded:?}"
        );
    }

    let mut failures = Vec::new();
    for engine in EXPECTED_ENGINES {
        let instance = ProviderInstanceId::parse(engine).expect("instance id");
        let started = Instant::now();
        let snapshot = match bootstrap.service.probe_active(&instance).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                eprintln!("{engine}: probe failed: {error}");
                failures.push(engine);
                continue;
            }
        };
        eprintln!(
            "{engine}: state={:?} installed={} available={} auth={:?} version={:?} models={} elapsed={:?} message={:?}",
            snapshot.state,
            snapshot.installed,
            snapshot.available,
            snapshot.auth_status,
            snapshot.version,
            snapshot.models.len(),
            started.elapsed(),
            snapshot.message,
        );
        if snapshot.state != ProviderHealthState::Ready || snapshot.models.is_empty() {
            failures.push(engine);
        }
    }

    let targets = bootstrap.execution_bridge.list_available_targets();
    eprintln!("execution bridge targets: {targets:?}");
    assert!(
        targets
            .iter()
            .any(|target| target.target_id == "opencode" && target.available),
        "the agent catalog must expose the local OpenCode instance"
    );

    assert!(
        failures.is_empty(),
        "engines that did not reach Ready with models: {failures:?}"
    );

    // Single-machine end-to-end: the exact `AgentExecutionPort` contract that card
    // translation and prompt optimization call, executed against the real local engine.
    for (purpose, prompt) in [
        (
            AgentExecutionPurpose::Translation,
            "Translate the sentence 'Hello, world.' into Chinese. Reply with the translation only.",
        ),
        (
            AgentExecutionPurpose::PromptOptimization,
            "Rewrite this into one concise instruction: please help me debug my rust code",
        ),
    ] {
        let request = AgentExecutionRequest {
            execution_id: format!("real-host-{}", uuid_like()),
            target: AgentExecutionTarget::for_instance(
                ProviderInstanceId::parse("opencode").expect("opencode"),
            ),
            purpose,
            mode: AgentExecutionMode::OneShot,
            prompt: prompt.to_string(),
            structured_input: None,
            limits: AgentExecutionLimits::default(),
            recall_tools: None,
            extra_env: Default::default(),
            approval_hook: None,
            cancellation: ExecutionCancellation::new(),
            observer: None,
        };
        let started = Instant::now();
        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(240),
            bootstrap.execution_bridge.execute(request),
        )
        .await;
        match outcome {
            Ok(Ok(response)) => {
                eprintln!(
                    "{purpose:?}: instance={:?} protocol={} chars={} elapsed={:?}",
                    response.resolved_instance_id,
                    response.protocol,
                    response.text.chars().count(),
                    started.elapsed()
                );
                assert!(
                    !response.text.trim().is_empty(),
                    "{purpose:?} returned empty text"
                );
            }
            Ok(Err(error)) => panic!("{purpose:?} execution failed: {error}"),
            Err(_) => panic!("{purpose:?} execution timed out"),
        }
    }
}

fn uuid_like() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default()
}
