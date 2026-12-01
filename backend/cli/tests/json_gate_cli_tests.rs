//! JSON 扩展参数分级门禁的端到端契约：真实二进制、真实参数解析。

use assert_cmd::Command;
use serde_json::Value;

thread_local! {
    static GATE_TEST_HOME: tempfile::TempDir = tempfile::tempdir()
        .expect("create isolated JSON gate test home");
}

fn gate_aiwc() -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    GATE_TEST_HOME.with(|home| {
        command
            .env("HOME", home.path())
            .env("ASSETIWEAVE_DB_PATH", home.path().join("app.db"))
            .env("ASSETIWEAVE_MEMORY_ROOT", home.path().join("memories"));
    });
    command
}

#[test]
fn json_only_flag_without_json_format_is_rejected() {
    let assert = gate_aiwc()
        .args(["conversation", "list", "--unprocessed"])
        .assert()
        .code(1);

    let stderr = String::from_utf8(assert.get_output().stderr.clone()).expect("valid utf8");
    assert!(
        stderr.contains("flag '--unprocessed' requires '--format json'"),
        "stderr should name the required format: {stderr}"
    );
    assert!(
        stderr.contains("aiwc conversation list --format json --unprocessed"),
        "stderr should offer a copy-pasteable hint: {stderr}"
    );
    assert!(
        assert.get_output().stdout.is_empty(),
        "human-mode rejection must not write to stdout"
    );
}

#[test]
fn json_only_flag_with_json_format_runs_normally() {
    let assert = gate_aiwc()
        .args(["conversation", "list", "--unprocessed", "--format", "json"])
        .assert()
        .success();

    let stdout = String::from_utf8(assert.get_output().stdout.clone()).expect("valid utf8");
    let json: Value = serde_json::from_str(&stdout).expect("json envelope");
    assert_eq!(json["ok"], true);
}

#[test]
fn human_help_hides_json_only_flags() {
    let assert = gate_aiwc()
        .args(["conversation", "list", "--help"])
        .assert()
        .success();
    let help = String::from_utf8(assert.get_output().stdout.clone()).expect("valid utf8");

    // 只判定 clap 生成的参数行；`after_long_help` 里的 Affordance 说明文本由
    // 内容资产 ticket 负责同步，不属于门禁机制本身。
    let option_rows: Vec<&str> = help
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("--"))
        .collect();

    for hidden in [
        "--unprocessed",
        "--offset",
        "--parent",
        "--adapter",
        "--current-project",
    ] {
        assert!(
            !option_rows.iter().any(|row| row.starts_with(hidden)),
            "human help must not advertise '{hidden}': {option_rows:?}"
        );
    }
    for visible in ["--limit", "--project", "--query"] {
        assert!(
            help.contains(visible),
            "human help should keep core arg '{visible}': {help}"
        );
    }
}

#[test]
fn aliased_invocation_is_gated_too() {
    let assert = gate_aiwc()
        .args(["c", "ls", "--current-project"])
        .assert()
        .code(1);
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).expect("valid utf8");
    assert!(
        stderr.contains("flag '--current-project' requires '--format json'"),
        "alias path must be gated: {stderr}"
    );
}
