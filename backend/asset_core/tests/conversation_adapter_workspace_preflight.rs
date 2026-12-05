//! #322：对话适配器工作区严格预检、文件树 Diff 与原子升级。
//!
//! 这些用例走 `AppService` 公共接缝，并在独立测试进程里运行：`ASSETIWEAVE_HOME`
//! 与当前工作目录都是进程级状态。

use asset_core::application::{AppService, ConversationAdapterWorkspaceUpgradeParams};
use asset_core::infrastructure::runtime::RuntimeRole;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

const PACKAGE_INVALID: &str = "conversation_adapter_package_invalid";
const VERSION_NOT_INCREMENTED: &str = "conversation_adapter_version_not_incremented";
const VERSION_DOWNGRADE: &str = "conversation_adapter_version_downgrade";
const CONFIRMATION_REQUIRED: &str = "conversation_adapter_confirmation_required";

struct TempHome {
    root: PathBuf,
    previous_home: Option<OsString>,
    previous_cwd: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let root = std::env::temp_dir().join(format!("aiw-322-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("home")).expect("create temp home");
        let previous_home = std::env::var_os("ASSETIWEAVE_HOME");
        std::env::set_var("ASSETIWEAVE_HOME", root.join("home"));
        let previous_cwd = std::env::current_dir().expect("read current dir");
        Self {
            root,
            previous_home,
            previous_cwd,
            _guard: guard,
        }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn adapter_root(&self) -> PathBuf {
        self.home().join("conversation-adapters")
    }

    fn db_path(&self) -> PathBuf {
        self.home().join("app.db")
    }

    fn workspace(&self, adapter_id: &str) -> PathBuf {
        self.root.join("source").join(adapter_id)
    }

    fn package_root(&self, package_id: &str) -> PathBuf {
        self.adapter_root().join("packages").join(package_id)
    }

    async fn service(&self) -> AppService {
        let runtime = AppService::bootstrap_runtime(self.db_path(), RuntimeRole::OneShot)
            .await
            .expect("bootstrap runtime");
        AppService::from_runtime(&runtime)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous_cwd);
        match self.previous_home.take() {
            Some(value) => std::env::set_var("ASSETIWEAVE_HOME", value),
            None => std::env::remove_var("ASSETIWEAVE_HOME"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn probe_script(revision: u32) -> String {
    format!(
        "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{{\"type\":\"complete\",\"item\":{{\"revision\":{revision}}}}}'\n"
    )
}

fn package_manifest(package_id: &str, adapter_id: Option<&str>, version: &str) -> String {
    let adapter_field = adapter_id
        .map(|adapter_id| format!("  \"adapter_id\": \"{adapter_id}\",\n"))
        .unwrap_or_default();
    format!(
        r#"{{
  "schema_version": 1,
  "package_id": "{package_id}",
{adapter_field}  "name": "Preflight Fixture",
  "version": "{version}",
  "min_core_version": "0.1.0",
  "record_kind": "session",
  "adapter_manifest": "conversation-adapter.json",
  "capabilities": ["probe", "read_session"],
  "runtime": {{ "protocol": "stdio-ndjson-v1" }},
  "changelog": []
}}"#
    )
}

fn adapter_manifest(adapter_id: &str, version: &str) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "{adapter_id}",
  "name": "Preflight Fixture",
  "version": "{version}",
  "protocol_version": 1,
  "command": ["adapter.sh"],
  "capabilities": ["probe", "read_session"],
  "input_kinds": ["directory"]
}}"#
    )
}

fn write_executable(dir: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join("adapter.sh");
    fs::write(&path, body).expect("write adapter script");
    let mut permissions = fs::metadata(&path).expect("adapter metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("make adapter executable");
}

/// 写一个结构完整的包目录。
fn write_package(dir: &Path, package_id: &str, adapter_id: &str, version: &str, script: &str) {
    fs::create_dir_all(dir).expect("create package dir");
    fs::write(
        dir.join("conversation-adapter-package.json"),
        package_manifest(package_id, None, version),
    )
    .expect("write package manifest");
    fs::write(
        dir.join("conversation-adapter.json"),
        adapter_manifest(adapter_id, version),
    )
    .expect("write adapter manifest");
    write_executable(dir, script);
}

fn tree_snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut snapshot = BTreeMap::new();
    collect_tree(root, root, &mut snapshot);
    snapshot
}

fn collect_tree(root: &Path, current: &Path, snapshot: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .expect("tree entry under root")
            .to_string_lossy()
            .to_string();
        if path.is_dir() {
            snapshot.insert(format!("{relative}/"), Vec::new());
            collect_tree(root, &path, snapshot);
        } else {
            snapshot.insert(relative, fs::read(&path).expect("read tree file"));
        }
    }
}

fn snapshot_dirs(package_root: &Path) -> Vec<String> {
    let versions = package_root.join("versions");
    let Ok(entries) = fs::read_dir(&versions) else {
        return Vec::new();
    };
    let mut names = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn db_fingerprint(home: &Path) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    (
        fs::read(home.join("app.db")).ok(),
        fs::read(home.join("app.db-wal")).ok(),
    )
}

/// 每个坏包场景对基准包做的破坏动作。
type Mutation = Box<dyn Fn(&Path)>;

fn upgrade_params(
    package_dir: Option<&Path>,
    developer: bool,
    dry_run: bool,
    yes: bool,
) -> ConversationAdapterWorkspaceUpgradeParams {
    ConversationAdapterWorkspaceUpgradeParams {
        package_dir: package_dir.map(|path| path.to_string_lossy().to_string()),
        source_dir: None,
        developer,
        dry_run,
        yes,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_regressions_are_blocked_with_a_structured_file_diff() {
    let home = TempHome::new("version-gate");
    let service = home.service().await;
    let source = home.workspace("gate");
    let package_id = "com.example.gate";

    write_package(&source, package_id, "gate", "1.0.0", &probe_script(1));
    let installed = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, true))
        .await
        .expect("install the first revision");
    let item = &installed["upgraded"][0];
    assert_eq!(item["status"], "installed");
    assert_eq!(item["installed"], true);
    assert_eq!(item["activated_version"], "1.0.0");
    assert_eq!(item["previous_version"], Value::Null);
    assert_eq!(installed["summary"]["installed"], 1);
    for field in [
        "adapter_id",
        "package_id",
        "status",
        "upgraded",
        "installed",
        "skipped",
        "reason",
        "version",
        "previous_version",
        "activated_version",
        "content_hash",
        "activated_hash",
        "source_dir",
        "managed_dir",
        "snapshot_path",
        "cleanup_warning",
    ] {
        assert!(
            item.get(field).is_some(),
            "unified entry must carry `{field}`"
        );
    }

    // 同版本改了内容：必须报错，并列出新增 / 修改 / 删除文件与字节变化。
    fs::write(source.join("adapter.sh"), probe_script(2)).expect("edit entry script");
    fs::write(source.join("notes.md"), "brand new file\n").expect("add file");
    fs::remove_file(source.join("unused.txt")).ok();
    let snapshots_before = snapshot_dirs(&home.package_root(package_id));
    let db_before = db_fingerprint(&home.home());
    let error = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, true))
        .await
        .expect_err("a changed package that keeps its version must be rejected");
    assert_eq!(error.code(), VERSION_NOT_INCREMENTED);
    let message = error.to_string();
    assert!(message.contains("adapter.sh"), "{message}");
    assert!(message.contains("notes.md"), "{message}");
    assert!(message.contains("increment `version`"), "{message}");
    assert_eq!(
        snapshot_dirs(&home.package_root(package_id)),
        snapshots_before,
        "a rejected version must not add a snapshot"
    );
    assert_eq!(
        db_fingerprint(&home.home()),
        db_before,
        "a rejected version must not touch the package database"
    );

    // 版本倒退：必须报错拒绝，而不是静默跳过。
    write_package(&source, package_id, "gate", "0.9.0", &probe_script(3));
    let downgrade = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, true))
        .await
        .expect_err("a downgrade must be rejected");
    assert_eq!(downgrade.code(), VERSION_DOWNGRADE);
    assert!(downgrade.to_string().contains("lower than"), "{downgrade}");
    assert_eq!(
        snapshot_dirs(&home.package_root(package_id)),
        snapshots_before
    );

    let active = service
        .load_conversation_adapter_package_by_adapter("gate")
        .await
        .expect("load active package")
        .expect("the first revision stays active");
    assert_eq!(active.version, "1.0.0");

    // 正常迭代：旧同包快照被清理，受管 <adapter_id> 内容与源一致。
    write_package(&source, package_id, "gate", "1.1.0", &probe_script(4));
    let upgraded = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, true))
        .await
        .expect("a bumped version upgrades");
    let item = &upgraded["upgraded"][0];
    assert_eq!(item["status"], "upgraded");
    assert_eq!(item["upgraded"], true);
    assert_eq!(item["activated_version"], "1.1.0");
    assert_eq!(item["previous_version"], "1.0.0");
    assert_eq!(item["version"], "1.1.0");
    let managed_dir = PathBuf::from(item["managed_dir"].as_str().expect("managed dir"));
    assert_eq!(
        tree_snapshot(&managed_dir),
        tree_snapshot(&source),
        "the managed <adapter_id> workspace must mirror the source"
    );
    let remaining = snapshot_dirs(&home.package_root(package_id));
    assert_eq!(remaining.len(), 1, "only the active snapshot may remain");
    assert!(remaining[0].starts_with("1.1.0-"));

    drop(service);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_packages_are_rejected_before_any_write_even_in_dry_run() {
    let home = TempHome::new("invalid-package");
    let service = home.service().await;
    let package_id = "com.example.invalid";
    let adapter_id = "invalid";

    let cases: Vec<(&str, Mutation, &str)> = vec![
        (
            "missing package manifest",
            Box::new(|dir: &Path| {
                fs::remove_file(dir.join("conversation-adapter-package.json"))
                    .expect("remove package manifest");
            }),
            "conversation-adapter-package.json",
        ),
        (
            "missing entry script",
            Box::new(|dir: &Path| {
                fs::remove_file(dir.join("adapter.sh")).expect("remove entry script");
            }),
            "entry script",
        ),
        (
            "adapter id drift in the package manifest",
            Box::new(|dir: &Path| {
                fs::write(
                    dir.join("conversation-adapter-package.json"),
                    package_manifest(package_id, Some("someone-else"), "1.0.0"),
                )
                .expect("rewrite package manifest");
            }),
            "does not match",
        ),
        (
            "dual manifest version mismatch",
            Box::new(|dir: &Path| {
                fs::write(
                    dir.join("conversation-adapter.json"),
                    adapter_manifest(adapter_id, "1.0.1"),
                )
                .expect("rewrite adapter manifest");
            }),
            "versions must match",
        ),
        (
            "missing web plugin entry",
            Box::new(|dir: &Path| {
                fs::write(
                    dir.join("conversation-adapter.json"),
                    adapter_manifest(adapter_id, "1.0.0").replace(
                        r#""input_kinds": ["directory"]"#,
                        r#""input_kinds": ["directory"],
  "web_plugin_protocol": 2,
  "web_entry": "web/plugin.mjs""#,
                    ),
                )
                .expect("add web entry declaration");
            }),
            "web plugin entry",
        ),
    ];

    for (label, mutate, expected) in cases {
        let source = home.workspace(&format!("{adapter_id}-{}", Uuid::new_v4()));
        write_package(&source, package_id, adapter_id, "1.0.0", &probe_script(1));
        mutate(&source);
        for dry_run in [true, false] {
            let managed_before = tree_snapshot(&home.adapter_root());
            let db_before = db_fingerprint(&home.home());
            let error = service
                .upgrade_conversation_adapter_workspace(upgrade_params(
                    Some(&source),
                    false,
                    dry_run,
                    true,
                ))
                .await
                .unwrap_err();
            assert_eq!(
                error.code(),
                PACKAGE_INVALID,
                "{label} (dry_run={dry_run}) must be a package error: {error}"
            );
            assert!(
                error.to_string().contains(expected),
                "{label} (dry_run={dry_run}): {error}"
            );
            assert_eq!(
                tree_snapshot(&home.adapter_root()),
                managed_before,
                "{label} (dry_run={dry_run}) must not write the managed directory"
            );
            assert_eq!(
                db_fingerprint(&home.home()),
                db_before,
                "{label} (dry_run={dry_run}) must not write the database"
            );
        }
    }

    drop(service);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_adapters_need_confirmation_and_dry_runs_stay_read_only() {
    let home = TempHome::new("confirmation");
    let service = home.service().await;
    let source = home.workspace("fresh");
    let package_id = "com.example.fresh";

    write_package(&source, package_id, "fresh", "1.0.0", &probe_script(1));

    // 用户模式默认拒绝静默落盘。
    let managed_before = tree_snapshot(&home.adapter_root());
    let db_before = db_fingerprint(&home.home());
    let error = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, false))
        .await
        .expect_err("a new adapter must not install without --yes");
    assert_eq!(error.code(), CONFIRMATION_REQUIRED);
    assert!(error.to_string().contains("--yes"), "{error}");
    assert_eq!(
        tree_snapshot(&home.adapter_root()),
        managed_before,
        "the confirmation gate must not write the managed directory"
    );
    assert_eq!(db_fingerprint(&home.home()), db_before);

    // --dry-run 只预览：零写盘、零写库，但给出完整预检信息。
    let preview = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, true, false))
        .await
        .expect("dry-run preview of a new adapter");
    let item = &preview["upgraded"][0];
    assert_eq!(preview["dry_run"], true);
    assert_eq!(item["status"], "preview");
    assert_eq!(item["installed"], false);
    assert_eq!(item["skipped"], true);
    assert_eq!(item["adapter_id"], "fresh");
    assert_eq!(item["package_id"], package_id);
    assert_eq!(
        item["file_diff"]["added_count"], 3,
        "previewing a brand new adapter reports every file as added"
    );
    assert_eq!(
        tree_snapshot(&home.adapter_root()),
        managed_before,
        "dry-run must not create any managed directory or snapshot"
    );
    assert_eq!(
        db_fingerprint(&home.home()),
        db_before,
        "dry-run must not write the database or its WAL"
    );

    // 传 --yes 后原子安装。
    let installed = service
        .upgrade_conversation_adapter_workspace(upgrade_params(Some(&source), false, false, true))
        .await
        .expect("install the new adapter");
    let item = &installed["upgraded"][0];
    assert_eq!(item["installed"], true);
    assert_eq!(item["activated_version"], "1.0.0");
    let snapshot = PathBuf::from(item["snapshot_path"].as_str().expect("snapshot path"));
    assert!(snapshot.is_dir(), "an immutable snapshot must exist");
    assert!(service
        .list_conversation_adapters()
        .await
        .expect("list adapters")
        .iter()
        .any(|adapter| adapter.id == "fresh"));
    let managed_dir = home.adapter_root().join("fresh");
    assert_eq!(
        tree_snapshot(&managed_dir),
        tree_snapshot(&source),
        "the managed workspace must mirror the installed source"
    );

    drop(service);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn developer_mode_overlays_repo_common_in_dry_run_and_keeps_managed_untouched_on_failure() {
    let home = TempHome::new("developer-stage-a");
    let service = home.service().await;
    let repo_adapters = home
        .root
        .join("repo")
        .join("builtin-assets")
        .join("adapters");
    let repo_common = repo_adapters.join("common");
    fs::create_dir_all(&repo_common).expect("create repo common");
    fs::write(repo_common.join("payload-policy.mjs"), "// v1 common\n")
        .expect("write repo common v1");

    let alpha = repo_adapters.join("alpha-dev");
    write_package(
        &alpha,
        "com.example.alpha-dev",
        "alpha-dev",
        "1.0.0",
        &probe_script(1),
    );
    fs::write(alpha.join("payload-policy.mjs"), "// bundled stale\n")
        .expect("write adapter payload-policy");

    let beta = repo_adapters.join("beta-dev");
    write_package(
        &beta,
        "com.example.beta-dev",
        "beta-dev",
        "1.0.0",
        &probe_script(1),
    );

    std::env::set_current_dir(home.root.join("repo")).expect("enter repo");
    service
        .upgrade_conversation_adapter_workspace(upgrade_params(None, true, false, false))
        .await
        .expect("initial developer install");

    // 1. 修改仓库 common/ 但未升版本：--developer --dry-run 必须叠加仓库 common/ 并报需升版本，
    //    且绝不能提前改写受管 common/ 或受管适配器工作区。
    fs::write(repo_common.join("payload-policy.mjs"), "// v2 common\n")
        .expect("edit repo common v2");
    let managed_before = tree_snapshot(&home.adapter_root());
    let db_before = db_fingerprint(&home.home());
    let err = service
        .upgrade_conversation_adapter_workspace(upgrade_params(None, true, true, false))
        .await
        .expect_err("repo common edit without version bump must be caught in dry-run");
    assert_eq!(err.code(), VERSION_NOT_INCREMENTED);
    assert_eq!(tree_snapshot(&home.adapter_root()), managed_before);
    assert_eq!(db_fingerprint(&home.home()), db_before);

    // 2. 升 alpha-dev 版本以接纳 v2 common，但同时令 beta-dev 在同一批中无升版本改动（或 probe 失败）：
    //    整个批次失败后，alpha-dev 的受管目录与受管 common/ 必须仍保持 v1 未被污染。
    write_package(
        &alpha,
        "com.example.alpha-dev",
        "alpha-dev",
        "1.1.0",
        &probe_script(2),
    );
    fs::write(alpha.join("payload-policy.mjs"), "// bundled stale\n")
        .expect("keep adapter payload-policy");
    fs::write(beta.join("adapter.sh"), "#!/bin/sh\nexit 1\n").expect("break beta probe");
    write_package(
        &beta,
        "com.example.beta-dev",
        "beta-dev",
        "1.1.0",
        "#!/bin/sh\nexit 1\n",
    );

    let batch_err = service
        .upgrade_conversation_adapter_workspace(upgrade_params(None, true, false, false))
        .await
        .expect_err("failing probe on beta-dev must abort the entire developer batch");
    assert!(!batch_err.to_string().is_empty());
    assert_eq!(
        tree_snapshot(&home.adapter_root()),
        managed_before,
        "failing developer batch must leave managed common/ and sibling workspaces untouched"
    );
    assert_eq!(
        db_fingerprint(&home.home()),
        db_before,
        "failing developer batch must leave database untouched"
    );

    drop(service);
}

/// #337：显式 `source_dir` 优先于「从当前工作目录逐级向上找 builtin-assets/adapters」。
///
/// 开发者可能在任意目录下（CI、脚本、别的 checkout）执行升级，因此源目录必须
/// 可以被显式锚定，而不是只能靠 cwd 祖先探测。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_source_dir_replaces_the_ancestor_probe() {
    let home = TempHome::new("source-dir");
    let service = home.service().await;

    // 一个与当前工作目录完全无关的 checkout。
    let checkout = home.root.join("checkout");
    let adapters_root = checkout.join("builtin-assets").join("adapters");
    fs::create_dir_all(adapters_root.join("common")).expect("create checkout common");
    write_package(
        &adapters_root.join("alpha"),
        "com.example.alpha",
        "alpha",
        "1.0.0",
        &probe_script(1),
    );

    let elsewhere = home.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("create unrelated cwd");
    let previous_cwd = std::env::current_dir().expect("read cwd");
    std::env::set_current_dir(&elsewhere).expect("move to unrelated cwd");

    // 仅靠 ancestors 探测：找不到，必须明确失败而不是去猜。
    let probe_error = service
        .upgrade_conversation_adapter_workspace(ConversationAdapterWorkspaceUpgradeParams {
            package_dir: None,
            source_dir: None,
            developer: true,
            dry_run: true,
            yes: true,
        })
        .await
        .expect_err("developer mode without a source dir has nothing to probe");
    assert_eq!(probe_error.code(), "not_found");

    // 显式源目录：跳过探测，按该 checkout 的全部适配器升级。
    let upgraded = service
        .upgrade_conversation_adapter_workspace(ConversationAdapterWorkspaceUpgradeParams {
            package_dir: None,
            source_dir: Some(checkout.to_string_lossy().to_string()),
            developer: true,
            dry_run: false,
            yes: true,
        })
        .await
        .expect("explicit source dir must drive the upgrade");
    assert_eq!(
        upgraded["source_root"],
        Value::String(adapters_root.to_string_lossy().to_string())
    );
    assert_eq!(upgraded["developer"], Value::Bool(true));
    assert_eq!(upgraded["upgraded"][0]["package_id"], "com.example.alpha");
    assert!(
        home.package_root("com.example.alpha")
            .join("versions")
            .is_dir(),
        "the package must land in the managed adapter directory"
    );

    // 源目录不存在时给出可理解的校验错误，而不是静默回退到探测。
    let missing = service
        .upgrade_conversation_adapter_workspace(ConversationAdapterWorkspaceUpgradeParams {
            package_dir: None,
            source_dir: Some(home.root.join("nope").to_string_lossy().to_string()),
            developer: true,
            dry_run: true,
            yes: true,
        })
        .await
        .expect_err("a missing source dir must fail");
    assert_eq!(missing.code(), "validation_error");
    assert!(missing
        .to_string()
        .contains("source directory was not found"));

    std::env::set_current_dir(&previous_cwd).expect("restore cwd");
    drop(service);
}
