//! #348 / T15: `aiwc conversation adapter enable|disable` 端到端契约。
//!
//! 只断言 CLI 公开面：两种输出模式、`plugins.json` 的实际内容、以及两态提示。
//! 每次调用都指向临时 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH`，
//! 绝不触碰真实 `~/.assetiweave`。

use assert_cmd::Command;
use serde_json::Value;

struct Isolated {
    _dir: tempfile::TempDir,
    home: std::path::PathBuf,
    db: std::path::PathBuf,
}

fn isolated() -> Isolated {
    let dir = tempfile::tempdir().expect("create isolated temp dir");
    let home = dir.path().join("home");
    let db = dir.path().join("app.db");
    Isolated {
        _dir: dir,
        home,
        db,
    }
}

fn aiwc(env: &Isolated) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", &env.home)
        .env("ASSETIWEAVE_HOME", &env.home)
        .env("ASSETIWEAVE_DB_PATH", &env.db);
    command
}

fn plugins_json(env: &Isolated) -> std::path::PathBuf {
    env.home.join("plugins.json")
}

#[test]
fn json_mode_enable_then_disable_round_trips_plugins_json() {
    let env = isolated();

    let enable = aiwc(&env)
        .args([
            "conversation",
            "adapter",
            "enable",
            "claude-code",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(enable.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&stdout).expect("json envelope");
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["adapterId"], "claude-code");
    assert_eq!(json["data"]["enabled"], true);
    assert_eq!(json["data"]["source"], "plugins.json");
    let plugins_file = json["data"]["pluginsFile"]
        .as_str()
        .expect("pluginsFile is a string");
    assert!(
        plugins_file.ends_with("plugins.json"),
        "confirmation must name the truth-source file: {plugins_file}"
    );
    // 无幽灵字段：JSON data 只有四个稳定键。
    let mut keys: Vec<&str> = json["data"]
        .as_object()
        .expect("data object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["adapterId", "enabled", "pluginsFile", "source"]);

    let raw = std::fs::read_to_string(plugins_json(&env)).expect("plugins.json written");
    assert!(raw.contains("claude-code"), "enable wrote the id: {raw}");

    let disable = aiwc(&env)
        .args([
            "conversation",
            "adapter",
            "disable",
            "claude-code",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8(disable.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&stdout).expect("json envelope");
    assert_eq!(json["data"]["enabled"], false);

    let raw = std::fs::read_to_string(plugins_json(&env)).expect("plugins.json readable");
    assert!(
        !raw.contains("claude-code"),
        "disable removed the id: {raw}"
    );
}

#[test]
fn human_mode_prints_confirmation_and_next_step() {
    let env = isolated();

    let enable = aiwc(&env)
        .args(["conversation", "adapter", "enable", "codex"])
        .assert()
        .success();
    let stdout = String::from_utf8(enable.get_output().stdout.clone()).unwrap();
    assert!(
        stdout.contains("Enabled conversation adapter `codex`"),
        "{stdout}"
    );
    assert!(
        stdout.contains("aiwc conversation sync --adapter codex"),
        "human mode must suggest the verification command: {stdout}"
    );

    let disable = aiwc(&env)
        .args(["conversation", "adapter", "disable", "codex"])
        .assert()
        .success();
    let stdout = String::from_utf8(disable.get_output().stdout.clone()).unwrap();
    assert!(
        stdout.contains("Disabled conversation adapter `codex`"),
        "{stdout}"
    );
    assert!(
        stdout.contains("aiwc conversation adapter inspect codex"),
        "{stdout}"
    );
}

#[test]
fn an_unwritable_id_fails_with_a_stable_json_error() {
    let env = isolated();

    let assert = aiwc(&env)
        .args([
            "conversation",
            "adapter",
            "enable",
            "../escape",
            "--format",
            "json",
        ])
        .assert()
        .failure();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    let json: Value = serde_json::from_str(&stdout).expect("json error envelope");
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"]["code"], "INVALID_PARAMETER");
    // 启动期的一次性 seed 可能已创建 plugins.json；关键是拒绝的 id 从未落盘。
    if let Ok(raw) = std::fs::read_to_string(plugins_json(&env)) {
        assert!(
            !raw.contains("escape"),
            "rejected id must not be written: {raw}"
        );
    }
}

#[test]
fn help_lists_both_toggle_commands() {
    let env = isolated();
    let assert = aiwc(&env)
        .args(["conversation", "adapter", "--help"])
        .assert()
        .success();
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("enable"), "{stdout}");
    assert!(stdout.contains("disable"), "{stdout}");
}
