#![cfg(unix)]

//! #422：`aiwc conversation list` 前置轻量同步、非阻塞降级与 `Last sync` 契约。
//!
//! 全部走黑盒：在临时 `HOME` 里用 `adapter upgrade` 装一个**伪装成 `codex`** 的
//! stdio 适配器脚本（只有内置 `codex-live` 来源会被自动播种），然后观察
//! `conversation list` 的 JSON `meta` / 人类输出 / 退出码 / 库内写入。
//!
//! 每次调用都指向临时 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH` /
//! `ASSETIWEAVE_MEMORY_ROOT`，绝不触碰真实 `~/.assetiweave`。

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 假适配器脚本的三种形态。
#[derive(Clone, Copy)]
enum Script {
    /// 正常吐出一条会话。
    Session,
    /// 任何请求都立刻失败退出。
    Failing,
    /// 任何请求都挂住不返回（用于验证预算超时）。
    Hanging,
}

struct Sandbox {
    _dir: tempfile::TempDir,
    home: PathBuf,
    db: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("create isolated temp dir");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("create isolated home");
        let db = dir.path().join("app.db");
        Self {
            _dir: dir,
            home,
            db,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
        command
            .env("HOME", &self.home)
            .env("ASSETIWEAVE_HOME", self.home.join("assetiweave-home"))
            .env("ASSETIWEAVE_DB_PATH", &self.db)
            .env("ASSETIWEAVE_MEMORY_ROOT", self.home.join("memories"));
        command
    }

    /// 写包 + `adapter upgrade --yes`：不声明启用，用于验证被禁用插件不会污染 `partial`。
    fn install_disabled(&self, adapter_id: &str, script: Script) {
        self.upgrade_fixture(adapter_id, "session", script);
    }

    /// 写 web 包 + `adapter upgrade --yes` + 启用，用于验证 `list` 默认跳过 web 适配器。
    fn install_web(&self, adapter_id: &str, script: Script) {
        self.upgrade_fixture(adapter_id, "web", script);
        self.enable_adapter(adapter_id);
    }

    /// 写包 + `adapter upgrade --yes` + `adapter enable`：非 dry-run 的升级会播种内置来源行，
    /// 再显式写入 ADR-0025 的 `plugin_enablements` 声明。
    fn install(&self, adapter_id: &str, script: Script) {
        self.upgrade_fixture(adapter_id, "session", script);
        self.enable_adapter(adapter_id);
    }

    fn upgrade_fixture(&self, adapter_id: &str, record_kind: &str, script: Script) {
        let dir = self._dir.path().join(format!("fixture-{adapter_id}"));
        write_adapter_package(&dir, adapter_id, record_kind, script);
        let output = self
            .command()
            .args(["conversation", "adapter", "upgrade"])
            .arg(&dir)
            .args(["--yes", "--format", "json"])
            .output()
            .expect("aiwc conversation adapter upgrade runs");
        assert!(
            output.status.success(),
            "adapter upgrade must succeed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn enable_adapter(&self, adapter_id: &str) {
        // `upgrade` 只落适配器行 + 播种内置来源，不写 `plugin_enablements`；
        // 启用是 ADR-0025 的唯一声明源，必须显式声明，否则同步空跑（no_enabled_plugins）。
        let enable = self
            .command()
            .args([
                "conversation",
                "adapter",
                "enable",
                adapter_id,
                "--format",
                "json",
            ])
            .output()
            .expect("aiwc conversation adapter enable runs");
        assert!(
            enable.status.success(),
            "adapter enable must succeed: stdout={} stderr={}",
            String::from_utf8_lossy(&enable.stdout),
            String::from_utf8_lossy(&enable.stderr)
        );
    }

    fn list_output(&self, extra: &[&str]) -> std::process::Output {
        self.command()
            .args(["conversation", "list"])
            .args(extra)
            .output()
            .expect("aiwc conversation list runs")
    }

    fn list_json(&self, extra: &[&str]) -> (Value, std::process::Output) {
        let mut args = vec!["--format", "json"];
        args.extend_from_slice(extra);
        let output = self.list_output(&args);
        let json = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
            panic!(
                "list JSON must parse: {err}; stdout={} stderr={}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (json, output)
    }

    fn count(&self, sql: &'static str) -> i64 {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let url = format!("sqlite://{}", self.db.display());
        rt.block_on(async {
            let pool = sqlx::SqlitePool::connect(&url)
                .await
                .expect("connect isolated sqlite");
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&pool)
                .await
                .expect("count rows")
        })
    }
}

fn write_adapter_package(dir: &Path, adapter_id: &str, record_kind: &str, script: Script) {
    use std::os::unix::fs::PermissionsExt;

    let package_id = format!("com.assetiweave.{adapter_id}-fixture");
    let capabilities = if record_kind == "web" {
        r#"["probe", "web_records", "list_sessions", "read_session"]"#
    } else {
        r#"["probe", "list_sessions", "read_session"]"#
    };
    let input_kinds = if record_kind == "web" {
        r#"["directory"]"#
    } else {
        r#"["live"]"#
    };
    std::fs::create_dir_all(dir).expect("create package dir");
    std::fs::write(
        dir.join("conversation-adapter-package.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
  "name": "Presync Fixture",
  "version": "9.9.9",
  "min_core_version": "0.1.0",
  "record_kind": "{record_kind}",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": {capabilities},
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
        ),
    )
    .expect("write package manifest");
    std::fs::write(
        dir.join("conversation-adapter.json"),
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{adapter_id}",
  "name": "Presync Fixture",
  "version": "9.9.9",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": {capabilities},
  "input_kinds": {input_kinds}
}}"#
        ),
    )
    .expect("write adapter manifest");

    let external_id = format!("fixture-{adapter_id}");
    let body = match script {
        Script::Session => format!(
            r#"#!/bin/sh
request=$(cat)
case "$request" in
  *probe*)
    printf '%s\n' '{{"type":"complete","item":{{"ok":true}}}}'
    ;;
  *list_sessions*)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session_descriptor","external_id":"{external_id}","version_token":"v1"}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1,"snapshot_complete":true}}}}'
    ;;
  *)
    printf '%s\n' '{{"type":"item","item":{{"kind":"session","session":{{"external_id":"{external_id}","source_fingerprint":"v1","turns":[{{"external_id":"turn-1","turn_index":0,"user_text":"hello","parts":[]}}]}}}}}}'
    printf '%s\n' '{{"type":"complete","item":{{"session_count":1}}}}'
    ;;
esac
"#
        ),
        Script::Failing => r#"#!/bin/sh
request=$(cat)
case "$request" in
  *probe*)
    printf '%s
' '{"type":"complete","item":{"ok":true}}'
    ;;
  *)
    exit 1
    ;;
esac
"#
        .to_string(),
        Script::Hanging => r#"#!/bin/sh
request=$(cat)
case "$request" in
  *probe*)
    printf '%s
' '{"type":"complete","item":{"ok":true}}'
    ;;
  *)
    sleep 30
    ;;
esac
"#
        .to_string(),
    };

    let executable = dir.join("adapter.sh");
    std::fs::write(&executable, body).expect("write adapter script");
    let mut permissions = std::fs::metadata(&executable)
        .expect("adapter metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&executable, permissions).expect("make adapter executable");
}

fn stderr_text(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn default_list_json_runs_presync_and_reports_strict_meta_shape() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);

    let (json, output) = sandbox.list_json(&[]);
    assert!(output.status.success(), "list must succeed");
    assert_eq!(json["ok"], true);
    assert_eq!(
        json["data"].as_array().expect("data is an array").len(),
        1,
        "the implicit sync must pull the new local session in before listing"
    );

    let meta = json["meta"].as_object().expect("meta must be present");
    let mut keys: Vec<&str> = meta.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec!["last_sync_at", "sync"],
        "meta must be exactly {{last_sync_at, sync}}"
    );

    assert!(
        json["meta"]["last_sync_at"].is_string(),
        "a successful sync must expose an RFC3339 last_sync_at: {json}"
    );
    let sync = json["meta"]["sync"]
        .as_object()
        .expect("sync must be an object");
    let mut sync_keys: Vec<&str> = sync.keys().map(String::as_str).collect();
    sync_keys.sort_unstable();
    assert_eq!(sync_keys, vec!["status", "warning"]);
    assert_eq!(json["meta"]["sync"]["status"], "ok");
    assert!(json["meta"]["sync"]["warning"].is_null());
}

#[test]
fn table_list_appends_last_sync_and_stays_clean_in_non_tty() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);

    let output = sandbox.list_output(&[]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        stdout.contains("Last sync:"),
        "table mode must append the Last sync line: {stdout}"
    );
    assert!(
        !stdout.contains("\"last_sync_at\""),
        "table mode must not leak the JSON meta: {stdout}"
    );
    assert!(
        stdout.contains("Showing latest 1 sessions"),
        "the existing footer must survive: {stdout}"
    );
    assert!(stdout.contains("Hint: use --time 24h"), "{stdout}");

    let stderr = stderr_text(&output);
    assert!(
        !stderr.contains('\r'),
        "non-TTY stderr must be clean: {stderr}"
    );
    assert!(
        !stderr.contains("\u{1b}["),
        "non-TTY stderr must not carry ANSI escapes: {stderr}"
    );
}

#[test]
fn no_sync_skips_presync_and_writes_nothing() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);
    // 干净沙箱里没有任何成功同步记录，所以 `--no-sync` 的 `last_sync_at` 只能是 null。

    let sessions_before = sandbox.count("SELECT COUNT(*) FROM conversation_sessions");
    let cursors_before = sandbox.count("SELECT COUNT(*) FROM conversation_sync_cursors");

    let (json, output) = sandbox.list_json(&["--no-sync"]);
    assert!(output.status.success());
    assert_eq!(json["meta"]["sync"]["status"], "skipped");
    assert!(
        json["meta"]["last_sync_at"].is_null(),
        "--no-sync must not report a sync timestamp"
    );
    assert_eq!(json["data"].as_array().expect("array").len(), 0);

    assert_eq!(
        sandbox.count("SELECT COUNT(*) FROM conversation_sessions"),
        sessions_before,
        "--no-sync must not import sessions"
    );
    assert_eq!(
        sandbox.count("SELECT COUNT(*) FROM conversation_sync_cursors"),
        cursors_before,
        "--no-sync must not advance sync cursors"
    );
}

#[test]
fn no_sync_keeps_reporting_the_last_successful_sync_time() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);

    // 第一次：默认 list 完成一次真实同步，落下一条成功游标。
    let (first, first_output) = sandbox.list_json(&[]);
    assert!(first_output.status.success());
    assert_eq!(first["meta"]["sync"]["status"], "ok");
    let first_last_sync = first["meta"]["last_sync_at"]
        .as_str()
        .expect("the first run must report a sync timestamp")
        .to_string();
    let sessions_after_first = sandbox.count("SELECT COUNT(*) FROM conversation_sessions");
    let cursors_after_first = sandbox.count("SELECT COUNT(*) FROM conversation_sync_cursors");

    // 第二次：`--no-sync` 不再同步，但历史同步时间必须照旧报告。
    let (second, second_output) = sandbox.list_json(&["--no-sync"]);
    assert!(second_output.status.success());
    assert_eq!(second["meta"]["sync"]["status"], "skipped");
    assert!(second["meta"]["sync"]["warning"].is_null());
    assert_eq!(
        second["meta"]["last_sync_at"].as_str(),
        Some(first_last_sync.as_str()),
        "--no-sync must keep reporting the last successful sync time"
    );
    assert_eq!(
        sandbox.count("SELECT COUNT(*) FROM conversation_sessions"),
        sessions_after_first,
        "--no-sync must not import sessions"
    );
    assert_eq!(
        sandbox.count("SELECT COUNT(*) FROM conversation_sync_cursors"),
        cursors_after_first,
        "--no-sync must not advance sync cursors"
    );

    // 表格模式同样不能把历史时间说成 never。
    let table = sandbox.list_output(&["--no-sync"]);
    assert!(table.status.success());
    let stdout = String::from_utf8_lossy(&table.stdout).to_string();
    assert!(stdout.contains("Last sync: "), "{stdout}");
    assert!(
        !stdout.contains("Last sync: never"),
        "--no-sync must not claim the scope was never synced: {stdout}"
    );
    assert!(
        !stderr_text(&table).contains("Warning:"),
        "--no-sync must stay silent"
    );
}

#[test]
fn failing_adapter_degrades_to_one_warning_and_keeps_exit_zero() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Failing);

    let (json, output) = sandbox.list_json(&[]);
    assert!(
        output.status.success(),
        "a failing presync must never fail the command"
    );
    assert_eq!(json["meta"]["sync"]["status"], "failed");
    let warning = json["meta"]["sync"]["warning"]
        .as_str()
        .expect("a degraded presync must carry a warning");
    assert!(
        warning.contains("codex"),
        "the warning must name the adapter: {warning}"
    );
    assert!(
        !stderr_text(&output).contains("Warning:"),
        "JSON mode must expose warnings via meta without polluting stderr: {}",
        stderr_text(&output)
    );
    assert_eq!(json["data"].as_array().expect("array").len(), 0);

    let table = sandbox.list_output(&[]);
    assert!(
        table.status.success(),
        "table mode must also keep exit 0 on failed presync"
    );
    let table_stdout = String::from_utf8_lossy(&table.stdout).to_string();
    assert!(
        table_stdout.contains("Last sync: never"),
        "table mode must still print Last sync on failure: {table_stdout}"
    );
    let stderr = stderr_text(&table);
    assert!(
        stderr.contains("Warning:") && stderr.contains("codex"),
        "table mode must emit a single-line warning on stderr: {stderr}"
    );
    assert!(
        !stderr.contains("Hint:"),
        "the presync warning must not carry next-step guidance: {stderr}"
    );
    let lines: Vec<&str> = stderr
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(lines.len(), 1, "stderr must be one line: {stderr}");
}

#[test]
fn tiny_budget_degrades_to_failed_without_waiting_the_default_ten_seconds() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Hanging);

    let started = std::time::Instant::now();
    let output = sandbox
        .command()
        .env("ASSETIWEAVE_CONVERSATION_LIST_SYNC_TIMEOUT_MS", "1")
        .args(["conversation", "list", "--format", "json"])
        .output()
        .expect("aiwc conversation list runs");
    let elapsed = started.elapsed();

    assert!(
        output.status.success(),
        "a timeout must never fail the command"
    );
    let json: Value = serde_json::from_slice(&output.stdout).expect("list JSON parses");
    assert_eq!(json["meta"]["sync"]["status"], "failed");
    let warning = json["meta"]["sync"]["warning"]
        .as_str()
        .expect("timeout must carry a warning");
    assert!(
        warning.contains("1ms"),
        "the warning must name the budget: {warning}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(8),
        "the 1ms budget must cancel long before the 10s default: {elapsed:?}"
    );
}

#[test]
fn clean_sandbox_reports_empty_and_table_still_prints_last_sync() {
    let sandbox = Sandbox::new();

    let (json, output) = sandbox.list_json(&[]);
    assert!(output.status.success());
    assert_eq!(json["meta"]["sync"]["status"], "empty");
    assert!(json["meta"]["last_sync_at"].is_null());
    assert!(
        !stderr_text(&output).contains("Warning:"),
        "an empty run must stay silent"
    );

    let table = sandbox.list_output(&[]);
    assert!(table.status.success());
    let stdout = String::from_utf8_lossy(&table.stdout).to_string();
    assert!(
        stdout.contains("No conversation sessions found."),
        "the empty-list message must survive: {stdout}"
    );
    assert!(
        stdout.contains("Last sync: never"),
        "the empty list must still print Last sync: {stdout}"
    );
    assert!(
        !stderr_text(&table).contains("Warning:"),
        "an empty run must stay silent in table mode too"
    );
}

#[test]
fn adapter_filter_only_syncs_the_named_adapter() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);
    sandbox.install("claude-code", Script::Session);

    let (json, output) = sandbox.list_json(&["--adapter", "codex"]);
    assert!(output.status.success());
    assert_eq!(json["meta"]["sync"]["status"], "ok");
    assert_eq!(json["data"].as_array().expect("array").len(), 1);
    assert_eq!(
        sandbox.count("SELECT COUNT(*) FROM conversation_sessions WHERE adapter_id = 'codex'"),
        1
    );
    assert_eq!(
        sandbox
            .count("SELECT COUNT(*) FROM conversation_sessions WHERE adapter_id = 'claude-code'"),
        0,
        "--adapter codex must not sync other adapters"
    );
}

#[test]
fn partial_sync_when_one_adapter_succeeds_and_another_fails() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);
    sandbox.install("claude-code", Script::Failing);

    let (json, output) = sandbox.list_json(&[]);
    assert!(output.status.success());
    assert_eq!(json["meta"]["sync"]["status"], "partial");
    assert_eq!(json["data"].as_array().expect("array").len(), 1);
    assert!(
        json["meta"]["last_sync_at"].is_string(),
        "partial sync with one succeeding adapter must record last_sync_at: {json}"
    );
    let warning = json["meta"]["sync"]["warning"]
        .as_str()
        .expect("partial sync must carry a warning");
    assert!(
        warning.contains("claude-code"),
        "partial warning must name the failing adapter: {warning}"
    );
    assert!(
        !stderr_text(&output).contains("Warning:"),
        "JSON mode must keep stderr clean: {}",
        stderr_text(&output)
    );

    let table = sandbox.list_output(&[]);
    assert!(table.status.success());
    let stdout = String::from_utf8_lossy(&table.stdout).to_string();
    assert!(stdout.contains("Last sync:"), "{stdout}");
    let stderr = stderr_text(&table);
    assert!(
        stderr.contains("Warning:") && stderr.contains("claude-code"),
        "table mode must print one stderr warning naming the failing adapter: {stderr}"
    );
    assert!(
        !stderr.contains("Hint:"),
        "table warning must not print next-step guidance: {stderr}"
    );
    let lines: Vec<&str> = stderr
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(lines.len(), 1, "stderr must be one line: {stderr}");
}

#[test]
fn disabled_adapter_does_not_turn_ok_into_partial() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);
    sandbox.install_disabled("claude-code", Script::Failing);

    let (json, output) = sandbox.list_json(&[]);
    assert!(output.status.success());
    assert_eq!(
        json["meta"]["sync"]["status"], "ok",
        "disabled adapters are intentional and must not degrade ok to partial: {json}"
    );
    assert!(json["meta"]["sync"]["warning"].is_null());
    assert_eq!(json["data"].as_array().expect("array").len(), 1);

    let table = sandbox.list_output(&[]);
    assert!(table.status.success());
    assert!(
        !stderr_text(&table).contains("Warning:"),
        "disabled adapters must not emit stderr warnings: {}",
        stderr_text(&table)
    );
}

#[test]
fn default_list_skips_web_adapter_and_web_adapter_filter_is_empty() {
    let sandbox = Sandbox::new();
    sandbox.install("codex", Script::Session);
    sandbox.install_web("chatgpt-web", Script::Failing);

    let (json, output) = sandbox.list_json(&[]);
    assert!(output.status.success());
    assert_eq!(
        json["meta"]["sync"]["status"], "ok",
        "default list presync must skip web adapters even if failing: {json}"
    );
    assert!(json["meta"]["sync"]["warning"].is_null());
    assert_eq!(json["data"].as_array().expect("array").len(), 1);

    let (web_json, web_output) = sandbox.list_json(&["--adapter", "chatgpt-web"]);
    assert!(web_output.status.success());
    assert_eq!(web_json["meta"]["sync"]["status"], "empty");
    assert!(web_json["meta"]["sync"]["warning"].is_null());
    assert!(web_json["meta"]["last_sync_at"].is_null());
    assert!(
        !stderr_text(&web_output).contains("Warning:"),
        "web adapter scope must stay silent: {}",
        stderr_text(&web_output)
    );
}
