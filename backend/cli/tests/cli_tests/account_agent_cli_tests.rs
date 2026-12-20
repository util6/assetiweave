//! `aiwc account` 控制面 Agent 账号资产的双模式端到端契约（#420）。
//!
//! 全程使用隔离的 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH`，因此
//! `control_plane.sqlite` 落在临时目录里，本机生产库一个字节都不会被触碰。
//!
//! 这里只断言**契约**（每条命令的人类表格 + `--format json` 载荷 + 稳定错误码），
//! 真实宿主上的握手与零残留由 `pnpm providers:verify-live` 负责。

use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

fn isolated_aiwc(home: &Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"));
    command
}

fn run_json(home: &Path, args: &[&str]) -> Value {
    let mut full = Vec::from(args);
    full.extend_from_slice(&["--format", "json"]);
    let output = isolated_aiwc(home).args(&full).output().expect("run aiwc");
    assert!(
        output.status.success(),
        "expected success for {full:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json envelope")
}

fn run_json_failure(home: &Path, args: &[&str]) -> Value {
    let mut full = Vec::from(args);
    full.extend_from_slice(&["--format", "json"]);
    let output = isolated_aiwc(home).args(&full).output().expect("run aiwc");
    assert!(
        !output.status.success(),
        "expected failure for {full:?}: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).expect("json error envelope")
}

fn run_table(home: &Path, args: &[&str]) -> String {
    let output = isolated_aiwc(home).args(args).output().expect("run aiwc");
    assert!(
        output.status.success(),
        "expected success for {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

#[test]
fn agent_scope_list_carries_layout_capabilities_quota_and_role_notes_in_both_modes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let _ = run_json(temp.path(), &["doctor"]);

    let json = run_json(temp.path(), &["account", "list", "--scope", "agent"]);
    assert_eq!(json["ok"], true);
    let rows = json["data"]
        .as_array()
        .expect("list payload must be an array");
    assert!(
        rows.len() >= 3,
        "the control plane seeds one native-primary account per built-in engine: {rows:?}"
    );
    for row in rows {
        assert!(row["instanceId"].is_string(), "{row}");
        assert!(row["engine"].is_string(), "{row}");
        assert_eq!(row["storageLayout"], "native_primary", "{row}");
        assert!(row["enabled"].is_boolean(), "{row}");
        assert!(row["status"].is_string(), "{row}");
        assert!(row["authStatus"].is_string(), "{row}");
        // `roleNotes` must be present as a key even when the user has not set one, so an agent
        // can tell "no note" from "field removed".
        assert!(row.get("roleNotes").is_some(), "{row}");
        assert!(row["capabilities"]["probeState"].is_string(), "{row}");
        assert!(row["capabilities"]["supported"].is_array(), "{row}");
        assert!(row["quota"]["quotaMode"].is_string(), "{row}");
        assert!(row["quota"]["refreshPolicy"].is_string(), "{row}");
        assert!(row["quota"]["windows"].is_array(), "{row}");
        assert!(row["quota"]["balances"].is_array(), "{row}");
    }

    let table = run_table(temp.path(), &["account", "list", "--scope", "agent"]);
    assert!(table.contains("INSTANCE"), "{table}");
    assert!(table.contains("LAYOUT"), "{table}");
    assert!(table.contains("CAPABILITIES"), "{table}");
    assert!(table.contains("QUOTA"), "{table}");
    assert!(table.contains("ROLE NOTES"), "{table}");
    assert!(table.contains("native_primary"), "{table}");
    assert!(table.contains("Agent account assets"), "{table}");
}

#[test]
fn agent_scope_list_filters_by_engine_and_enabled_state() {
    let temp = tempfile::tempdir().expect("tempdir");
    let _ = run_json(temp.path(), &["doctor"]);

    let codex = run_json(
        temp.path(),
        &["account", "list", "--scope", "agent", "--engine", "codex"],
    );
    let codex_rows = codex["data"].as_array().expect("array");
    assert_eq!(codex_rows.len(), 1, "{codex_rows:?}");
    assert_eq!(codex_rows[0]["engine"], "codex");

    let disabled = run_json(
        temp.path(),
        &["account", "list", "--scope", "agent", "--state", "disabled"],
    );
    assert_eq!(disabled["data"], Value::Array(Vec::new()));

    let enabled = run_json(
        temp.path(),
        &["account", "list", "--scope", "agent", "--state", "enabled"],
    );
    assert!(!enabled["data"].as_array().expect("array").is_empty());

    let unknown = run_json_failure(
        temp.path(),
        &[
            "account",
            "list",
            "--scope",
            "agent",
            "--engine",
            "not-an-engine!!",
        ],
    );
    assert_eq!(unknown["ok"], false);
    assert_eq!(unknown["error"]["code"], "INVALID_PARAMETER");
}

#[test]
fn the_unified_scope_stays_byte_compatible_and_rejects_agent_only_filters() {
    let temp = tempfile::tempdir().expect("tempdir");
    let _ = run_json(temp.path(), &["doctor"]);

    // Historical default: main-database unified accounts, payload unchanged.
    let unified = run_json(temp.path(), &["account", "list"]);
    assert_eq!(unified["ok"], true);
    assert_eq!(unified["data"], Value::Array(Vec::new()));

    let rejected = run_json_failure(temp.path(), &["account", "list", "--engine", "codex"]);
    assert_eq!(rejected["ok"], false);
    assert_eq!(rejected["error"]["code"], "INVALID_PARAMETER");
    assert!(rejected["error"]["hint"]
        .as_str()
        .expect("hint")
        .contains("--scope agent"));
}

#[test]
fn show_renders_one_account_in_both_modes_and_fails_cleanly_when_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let _ = run_json(temp.path(), &["doctor"]);

    let json = run_json(temp.path(), &["account", "show", "codex"]);
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["instanceId"], "codex");
    assert_eq!(json["data"]["engine"], "codex");
    assert_eq!(json["data"]["storageLayout"], "native_primary");
    assert!(json["data"]["capabilities"]["probeState"].is_string());
    assert!(json["data"]["quota"]["quotaMode"].is_string());

    let table = run_table(temp.path(), &["account", "show", "codex"]);
    assert!(table.contains("Agent account `codex`"), "{table}");
    assert!(table.contains("Layout"), "{table}");
    assert!(table.contains("Role notes"), "{table}");
    assert!(table.contains("Quota"), "{table}");

    let missing = run_json_failure(temp.path(), &["account", "show", "no-such-account"]);
    assert_eq!(missing["ok"], false);
    assert_eq!(missing["error"]["code"], "ACCOUNT_NOT_FOUND");
}

#[test]
fn quota_serves_the_cache_by_default_and_keeps_the_manual_only_policy_visible() {
    let temp = tempfile::tempdir().expect("tempdir");

    let cached = run_json(temp.path(), &["account", "quota", "codex"]);
    assert_eq!(cached["ok"], true);
    assert_eq!(cached["data"]["source"], "cache");
    assert_eq!(cached["data"]["outcome"], "cache");
    assert_eq!(
        cached["data"]["quota"]["refreshPolicy"],
        "auto_with_cooldown"
    );

    // The only path allowed to read Antigravity quota is this explicit `--refresh`, and the
    // `manual_only` policy must survive it in the payload.
    let refreshed = run_json(
        temp.path(),
        &["account", "quota", "antigravity", "--refresh"],
    );
    assert_eq!(refreshed["ok"], true);
    assert_eq!(refreshed["data"]["source"], "manual_refresh");
    assert_eq!(refreshed["data"]["quota"]["refreshPolicy"], "manual_only");
    assert_eq!(refreshed["data"]["quota"]["manualOnly"], true);

    let table = run_table(temp.path(), &["account", "quota", "codex"]);
    assert!(table.contains("Agent account `codex` quota"), "{table}");
    assert!(table.contains("Source"), "{table}");
    assert!(table.contains("cache"), "{table}");
}

#[test]
fn import_needs_exactly_one_mode_and_an_explicit_confirmation() {
    let temp = tempfile::tempdir().expect("tempdir");

    let neither = run_json_failure(temp.path(), &["account", "import"]);
    assert_eq!(neither["error"]["code"], "INVALID_PARAMETER");

    let both = run_json_failure(
        temp.path(),
        &["account", "import", "--preview", "--apply", "--yes"],
    );
    assert_eq!(both["error"]["code"], "INVALID_PARAMETER");

    let unconfirmed = run_json_failure(temp.path(), &["account", "import", "--apply"]);
    assert_eq!(unconfirmed["error"]["code"], "CONFIRMATION_REQUIRED");
    assert!(unconfirmed["error"]["hint"]
        .as_str()
        .expect("hint")
        .contains("--apply --yes"));
}

#[test]
fn import_preview_reads_an_explicit_root_and_reports_zero_candidates() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");

    let json = run_json(
        home.path(),
        &[
            "account",
            "import",
            "--preview",
            "--source",
            root.path().to_str().expect("utf8 path"),
        ],
    );
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["mode"], "preview");
    assert_eq!(json["data"]["items"], Value::Array(Vec::new()));
    assert_eq!(json["data"]["newCount"], 0);

    let table = run_table(
        home.path(),
        &[
            "account",
            "import",
            "--preview",
            "--source",
            root.path().to_str().expect("utf8 path"),
        ],
    );
    assert!(
        table.contains("External account import preview (read-only)"),
        "{table}"
    );

    let bad_root = run_json_failure(
        home.path(),
        &[
            "account",
            "import",
            "--preview",
            "--source",
            "/definitely/not/here",
        ],
    );
    assert_eq!(bad_root["error"]["code"], "INVALID_PARAMETER");
}

#[test]
fn probe_and_quota_are_discoverable_in_the_zero_side_effect_help_map() {
    let temp = tempfile::tempdir().expect("tempdir");
    let db = temp.path().join("app.db");
    let assert = isolated_aiwc(temp.path())
        .args(["account", "--help-all"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    for leaf in ["show", "probe", "quota", "import"] {
        assert!(
            stdout.contains(&format!("## `aiwc account {leaf}`")),
            "missing leaf `{leaf}` in the account help map:\n{stdout}"
        );
    }
    assert!(
        !db.exists(),
        "--help-all must never create the SQLite database: {}",
        db.display()
    );
}
