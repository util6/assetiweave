use super::{is_plugins_json_entry, PluginsContent, PluginsFileChannel, COALESCE_WINDOW};
use crate::state_invalidation::payload::{StateInvalidatedPayload, PLUGIN_CONFIG_DOMAINS};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Generous upper bound for the *first* report. The implementation budget is
/// 100 ms end to end; a wide margin keeps the test from flaking on a loaded CI box.
const FIRST_REPORT_BUDGET: Duration = Duration::from_secs(5);
/// Window in which a *second* report would be visible if the channel double-fired.
const SILENCE_BUDGET: Duration = Duration::from_millis(800);

struct Harness {
    _directory: tempfile::TempDir,
    plugins_json: PathBuf,
    reports: Receiver<StateInvalidatedPayload>,
    _channel: PluginsFileChannel,
}

impl Harness {
    fn start(existing_content: Option<&str>) -> Self {
        let directory = tempfile::tempdir().expect("temp dir");
        let plugins_json = directory.path().join("plugins.json");
        if let Some(content) = existing_content {
            std::fs::write(&plugins_json, content).expect("seed plugins.json");
        }
        let (send, reports) = std::sync::mpsc::channel();
        let channel = PluginsFileChannel::start(
            plugins_json.clone(),
            Box::new(|| "tenant-active".to_string()),
            Box::new(move |payload| {
                let _ = send.send(payload);
            }),
        )
        .expect("watch plugins.json");
        Self {
            _directory: directory,
            plugins_json,
            reports,
            _channel: channel,
        }
    }

    fn write(&self, content: &str) {
        std::fs::write(&self.plugins_json, content).expect("write plugins.json");
    }

    /// Atomic replacement: sibling temp file, then rename over the target.
    fn write_atomically(&self, content: &str) {
        let directory = self.plugins_json.parent().expect("parent");
        let temp = directory.join(format!(
            ".plugins.json.{}-{}.tmp",
            std::process::id(),
            unique_suffix()
        ));
        std::fs::write(&temp, content).expect("write temp");
        std::fs::rename(&temp, &self.plugins_json).expect("rename over target");
    }

    fn expect_report(&self) -> StateInvalidatedPayload {
        self.reports
            .recv_timeout(FIRST_REPORT_BUDGET)
            .expect("expected a state-invalidated report")
    }

    fn expect_silence(&self, budget: Duration) {
        if let Ok(payload) = self.reports.recv_timeout(budget) {
            panic!("expected no report, got {payload:?}");
        }
    }
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}

fn expected_domains() -> Vec<String> {
    PLUGIN_CONFIG_DOMAINS
        .iter()
        .map(|token| (*token).to_string())
        .collect()
}

#[test]
fn a_direct_rewrite_reports_plugins_and_adapters_for_the_active_tenant() {
    let harness = Harness::start(Some(r#"{"schemaVersion":1,"enabledPlugins":[]}"#));

    harness.write(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.a"]}"#);

    let payload = harness.expect_report();
    assert_eq!(payload.tenant_id, "tenant-active");
    assert_eq!(payload.domains, expected_domains());
    assert_eq!(payload.domains, vec!["plugins", "adapters"]);
}

#[test]
fn an_atomic_temp_file_rename_is_detected_exactly_once() {
    let harness = Harness::start(Some(r#"{"schemaVersion":1,"enabledPlugins":[]}"#));

    harness.write_atomically(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.b"]}"#);

    let payload = harness.expect_report();
    assert_eq!(payload.domains, expected_domains());
    // temp creation + rename must collapse into one report, not two.
    harness.expect_silence(SILENCE_BUDGET);
}

#[test]
fn rewriting_identical_content_is_silent() {
    let content = r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.c"]}"#;
    let harness = Harness::start(Some(content));

    harness.write(content);

    harness.expect_silence(SILENCE_BUDGET);
}

#[test]
fn a_preexisting_file_never_reports_on_start_and_the_watch_still_works() {
    let harness = Harness::start(Some(r#"{"schemaVersion":1,"enabledPlugins":[]}"#));

    harness.expect_silence(Duration::from_millis(400));
    harness.write(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.d"]}"#);

    assert_eq!(harness.expect_report().domains, expected_domains());
}

#[test]
fn writing_the_file_into_existence_reports_it() {
    let harness = Harness::start(None);

    harness.write(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.e"]}"#);

    assert_eq!(harness.expect_report().domains, expected_domains());
}

#[test]
fn unrelated_files_in_the_home_directory_are_ignored() {
    let harness = Harness::start(Some(r#"{"schemaVersion":1,"enabledPlugins":[]}"#));
    let home = harness.plugins_json.parent().expect("home");

    // The home directory also holds `app.db*`: a commit must never look like a
    // plugin config change.
    std::fs::write(home.join("app.db-wal"), b"not a plugin list").expect("write wal");
    std::fs::write(home.join("notes.txt"), b"hello").expect("write notes");

    harness.expect_silence(SILENCE_BUDGET);
}

#[test]
fn only_the_plugin_entry_names_are_recognised() {
    let home = Path::new("/tmp/home");
    assert!(is_plugins_json_entry(&home.join("plugins.json")));
    assert!(is_plugins_json_entry(
        &home.join(".plugins.json.4242-7.tmp")
    ));
    assert!(!is_plugins_json_entry(&home.join("app.db")));
    assert!(!is_plugins_json_entry(&home.join("app.db-wal")));
    assert!(!is_plugins_json_entry(&home.join("plugins.json.bak")));
    assert!(!is_plugins_json_entry(home));
}

/// Ticket #350 acceptance: an external editor rewrite must be announced in under
/// 100 ms. Measured end to end from the `write(2)` syscall, i.e. OS notification
/// delivery + the coalescing window + one content hash.
///
/// The first change is a warm-up: it pays for FSEvents stream start-up, which only
/// ever happens once per process in production. Steady state is what the budget is
/// about, and that is what the assertion measures.
#[test]
fn an_external_rewrite_is_reported_within_the_latency_budget() {
    let harness = Harness::start(Some(r#"{"schemaVersion":1,"enabledPlugins":[]}"#));

    harness.write(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.warmup"]}"#);
    harness.expect_report();

    let started = std::time::Instant::now();
    harness.write(r#"{"schemaVersion":1,"enabledPlugins":["com.assetiweave.latency"]}"#);
    let payload = harness.expect_report();
    let elapsed = started.elapsed();

    assert_eq!(payload.domains, expected_domains());
    assert!(
        elapsed < Duration::from_millis(100),
        "plugins.json change reported after {elapsed:?}, budget is 100 ms"
    );
}

#[test]
fn coalescing_window_stays_inside_the_latency_budget() {
    assert!(
        COALESCE_WINDOW < Duration::from_millis(100),
        "debounce must leave room for OS notification + read inside the 100 ms budget"
    );
}

#[test]
fn missing_file_and_empty_file_are_different_identities() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("plugins.json");

    assert_eq!(PluginsContent::read(&path), PluginsContent::Missing);
    std::fs::write(&path, b"").expect("write empty");
    assert_ne!(PluginsContent::read(&path), PluginsContent::Missing);
}
