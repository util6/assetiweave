//! #352: `aiwc conversation sync` 的人机二态输出守卫。
//!
//! 空跑不是失败（退出码仍是 0/1 二态），但人类模式必须写明原因与下一步命令，
//! JSON 模式必须透出 #349 的 `outcome` / `skippedPlugins` 供脚本判定。

use assert_cmd::Command;
use serde_json::Value;

fn aiwc(home: &std::path::Path) -> Command {
    let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home.join("assetiweave-home"))
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
        .env("ASSETIWEAVE_MEMORY_ROOT", home.join("memories"));
    command
}

fn run_sync(home: &std::path::Path, extra: &[&str]) -> std::process::Output {
    let mut command = aiwc(home);
    command.arg("conversation").arg("sync").args(extra);
    command.output().expect("aiwc conversation sync runs")
}

#[test]
fn human_mode_names_the_empty_run_reason_and_next_command() {
    let temp = tempfile::tempdir().unwrap();

    let output = run_sync(temp.path(), &[]);
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();

    assert!(
        output.status.success(),
        "空跑绝不是失败：#320 退出码仍为 0\nstdout:\n{stdout}"
    );
    assert!(
        stdout.contains("no conversation plugin is installed"),
        "人类模式必须给出空跑原因，实际输出：\n{stdout}"
    );
    assert!(
        stdout.contains("Reason: no_installed_plugins"),
        "人类模式必须暴露可判定的 reason 字段，实际输出：\n{stdout}"
    );
    assert!(
        stdout.contains("aiwc conversation adapter upgrade"),
        "人类模式必须给出可复制的引导命令，实际输出：\n{stdout}"
    );
    assert!(
        stdout.contains("aiwc conversation sync"),
        "引导必须以重新同步收尾，实际输出：\n{stdout}"
    );
    assert!(
        !stdout.contains("\"outcome\""),
        "人类模式不应回落到原始 JSON，实际输出：\n{stdout}"
    );
}

#[test]
fn json_mode_exposes_outcome_and_skipped_plugins() {
    let temp = tempfile::tempdir().unwrap();

    let output = run_sync(temp.path(), &["--format", "json"]);
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).expect("json envelope");

    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["outcome"], "no_installed_plugins");
    assert!(
        json["data"]["skippedPlugins"].is_array(),
        "skippedPlugins 必须始终存在（空数组也算），实际：{}",
        json["data"]["skippedPlugins"]
    );
    assert_eq!(json["data"]["results"].as_array().map(Vec::len), Some(0));
}

#[test]
fn unknown_adapter_stays_on_the_binary_exit_code_contract() {
    let temp = tempfile::tempdir().unwrap();

    let output = run_sync(temp.path(), &["--adapter", "does-not-exist"]);

    assert_eq!(
        output.status.code(),
        Some(1),
        "空跑以外的错误仍走 0/1 二态，不引入新退出码"
    );
}
