//! #466 `aiwc skill group switch` 与 `aiwc skill mounts` 端到端契约。
//!
//! 全部通过隔离临时 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH` 驱动真实
//! `aiwc` 二进制：互斥切换预览零副作用、`--yes` 收敛（保留交集 / 挂载新增 /
//! 卸载组外受管 / 跳过异常）、同名冲突原子拒绝，以及四种物理挂载态、组合筛选、
//! `--issues-only` 与 `--refresh` 快照回写。

use assert_cmd::Command;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Output;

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

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::cargo_bin("aiwc").expect("aiwc binary is built");
        command
            .env("HOME", &self.home)
            .env("ASSETIWEAVE_HOME", &self.home)
            .env("ASSETIWEAVE_DB_PATH", &self.db)
            .args(args);
        command
    }

    fn run_json_raw(&self, args: &[&str]) -> Output {
        let mut full_args: Vec<&str> = args.to_vec();
        if !full_args.contains(&"--format") {
            full_args.extend_from_slice(&["--format", "json"]);
        }
        self.command(&full_args).output().expect("run aiwc")
    }

    fn run_json_ok(&self, args: &[&str]) -> Value {
        let output = self.run_json_raw(args);
        assert!(
            output.status.success(),
            "aiwc {:?} failed:\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let envelope: Value = serde_json::from_slice(&output.stdout).expect("valid json envelope");
        assert_eq!(envelope["ok"], true, "unexpected envelope: {envelope}");
        envelope["data"].clone()
    }

    fn run_failure_json(&self, args: &[&str]) -> Value {
        let output = self.run_json_raw(args);
        assert!(
            !output.status.success(),
            "aiwc {:?} unexpectedly succeeded:\nstdout: {}",
            args,
            String::from_utf8_lossy(&output.stdout)
        );
        let envelope: Value = serde_json::from_slice(&output.stdout).expect("json error envelope");
        assert_eq!(envelope["ok"], false, "unexpected envelope: {envelope}");
        envelope
    }

    fn run_table_stdout(&self, args: &[&str]) -> String {
        let output = self.command(args).output().expect("run aiwc");
        assert!(
            output.status.success(),
            "aiwc {:?} failed:\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("utf8 stdout")
    }
}

fn write_skill(root: &Path, dir_name: &str, description: &str) {
    let skill_dir = root.join(dir_name);
    std::fs::create_dir_all(&skill_dir).expect("create skill dir");
    std::fs::write(
        skill_dir.join("SKILL.md"),
        format!("---\nname: {dir_name}\ndescription: {description}\n---\n# {dir_name}\n"),
    )
    .expect("write SKILL.md");
}

fn add_source(sandbox: &Sandbox, name: &str, root: &Path) {
    sandbox.run_json_ok(&[
        "source",
        "add",
        "--path",
        root.to_str().expect("utf8 source root"),
        "--name",
        name,
        "--kind",
        "skill",
    ]);
}

fn scan_skills(sandbox: &Sandbox) {
    let data = sandbox.run_json_ok(&["source", "scan", "--kind", "skill"]);
    assert!(data.is_array(), "scan returns asset list: {data}");
}

fn skill_id(sandbox: &Sandbox, name: &str, source_name: &str) -> String {
    let skills = sandbox.run_json_ok(&["skill", "list"]);
    skills
        .as_array()
        .expect("skill list array")
        .iter()
        .find(|row| row["name"] == name && row["source_name"] == source_name)
        .unwrap_or_else(|| panic!("missing skill {name} from {source_name}: {skills}"))["id"]
        .as_str()
        .expect("asset id")
        .to_string()
}

fn create_group(sandbox: &Sandbox, name: &str, member_refs: &[&str]) -> String {
    let mut args: Vec<String> = vec![
        "skill".to_string(),
        "group".to_string(),
        "create".to_string(),
        "--name".to_string(),
        name.to_string(),
    ];
    for member in member_refs {
        args.push("--member".to_string());
        args.push((*member).to_string());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let created = sandbox.run_json_ok(&refs);
    created["group"]["id"]
        .as_str()
        .expect("created group id")
        .to_string()
}

fn seed_custom_profile(sandbox: &Sandbox, id: &str, name: &str, target_path: &str) {
    let payload = json!({
        "id": id,
        "name": name,
        "app_kind": "custom",
        "target_provider_id": "custom",
        "target_paths": [target_path],
        "supported_kinds": ["skill"],
        "deployment_strategy": "symlink_to_source",
        "enabled": true,
        "include": {"kinds": ["skill"], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "exclude": {"kinds": [], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "safety": {"allow_remove": false, "allow_overwrite": false}
    })
    .to_string();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url)
            .await
            .expect("connect isolated sqlite db");
        sqlx::query(
            "INSERT INTO skill_mount_targets (
                id, name, provider_id, strategy, target_dir,
                enabled, allow_remove, allow_overwrite, config_json, created_at, updated_at
             ) VALUES (?1, ?2, 'custom', 'symlink_to_source', ?3, 1, 0, 0, ?4, ?5, ?5)",
        )
        .bind(id)
        .bind(name)
        .bind(target_path)
        .bind(payload)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert custom profile");
    });
}

fn seed_mountable_profile(sandbox: &Sandbox, root: &Path, id: &str, name: &str) -> PathBuf {
    let target_dir = root.join(format!("target-{id}"));
    std::fs::create_dir_all(&target_dir).expect("create target dir");
    seed_custom_profile(
        sandbox,
        id,
        name,
        target_dir.to_str().expect("utf8 target dir"),
    );
    target_dir
}

fn dir_entries(path: &Path) -> Vec<String> {
    let mut names = std::fs::read_dir(path)
        .unwrap_or_else(|err| panic!("read_dir {}: {err}", path.display()))
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn assert_symlink_to(link: &Path, source: &Path) {
    let metadata = std::fs::symlink_metadata(link)
        .unwrap_or_else(|err| panic!("missing symlink {}: {err}", link.display()));
    assert!(
        metadata.file_type().is_symlink(),
        "{} is not a symlink",
        link.display()
    );
    let target = std::fs::read_link(link).expect("read symlink target");
    let resolved = if target.is_absolute() {
        target
    } else {
        link.parent().expect("link parent").join(target)
    };
    assert_eq!(
        resolved.canonicalize().expect("canonical link target"),
        source.canonicalize().expect("canonical source"),
        "symlink {} must point directly at {}",
        link.display(),
        source.display()
    );
}

fn asset_mount_states(sandbox: &Sandbox) -> Vec<(String, String, bool)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url)
            .await
            .expect("connect isolated sqlite db");
        let rows = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT skill_id, target_id, enabled FROM skill_mounts ORDER BY skill_id, target_id",
        )
        .fetch_all(&pool)
        .await
        .expect("query skill_mounts");
        rows.into_iter()
            .map(|(asset_id, profile_id, enabled)| (asset_id, profile_id, enabled != 0))
            .collect()
    })
}

fn find_status<'a>(rows: &'a [Value], skill_name: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["skill_name"] == skill_name)
        .unwrap_or_else(|| panic!("missing mount status for {skill_name} in {rows:?}"))
}

struct SwitchScenario {
    sandbox: Sandbox,
    source: PathBuf,
    target: PathBuf,
    alpha_id: String,
    beta_id: String,
    gamma_id: String,
    delta_id: String,
    group_one: String,
    group_two: String,
}

/// Group One = {alpha, beta}; Group Two = {beta, gamma}.
/// 预挂载 alpha（keep）与 delta（组外受管 -> unmount）；gamma 目标路径放置外部目录（skipped）。
fn seed_switch_scenario() -> SwitchScenario {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    write_skill(&source, "gamma-skill", "Gamma");
    write_skill(&source, "delta-skill", "Delta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let alpha_id = skill_id(&sandbox, "alpha-skill", "Local Source");
    let beta_id = skill_id(&sandbox, "beta-skill", "Local Source");
    let gamma_id = skill_id(&sandbox, "gamma-skill", "Local Source");
    let delta_id = skill_id(&sandbox, "delta-skill", "Local Source");
    let group_one = create_group(&sandbox, "Group One", &["alpha-skill", "beta-skill"]);
    let group_two = create_group(&sandbox, "Group Two", &["beta-skill", "gamma-skill"]);
    let target = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");

    sandbox.run_json_ok(&[
        "skill",
        "mount",
        "alpha-skill",
        "delta-skill",
        "--profile",
        "custom-one",
    ]);
    let conflict_path = target.join("gamma-skill");
    std::fs::create_dir_all(&conflict_path).expect("create conflict dir");
    std::fs::write(conflict_path.join("foreign.txt"), "foreign").expect("write conflict file");

    SwitchScenario {
        sandbox,
        source,
        target,
        alpha_id,
        beta_id,
        gamma_id,
        delta_id,
        group_one,
        group_two,
    }
}

#[test]
fn group_switch_preview_reports_plan_with_zero_side_effects() {
    let scenario = seed_switch_scenario();
    let sandbox = &scenario.sandbox;
    let target = &scenario.target;
    let before_entries = dir_entries(target);
    let before_mounts = asset_mount_states(sandbox);
    assert_eq!(
        before_entries,
        vec![
            "alpha-skill".to_string(),
            "delta-skill".to_string(),
            "gamma-skill".to_string()
        ]
    );

    let plan = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "Group Two",
        "--profile",
        "Custom One",
    ]);
    assert_eq!(plan["action"], "group_switch");
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["applied"], false);
    assert_eq!(plan["profile_id"], "custom-one");
    assert_eq!(plan["profile_name"], "Custom One");
    assert_eq!(plan["keep_count"], 1);
    assert_eq!(plan["mount_count"], 1);
    assert_eq!(plan["unmount_count"], 1);
    assert_eq!(plan["skipped_count"], 1);
    assert_eq!(plan["error_count"], 0);
    assert_eq!(plan["errors"], json!([]));
    assert_eq!(plan["statuses"], json!([]));
    assert_eq!(plan["keep"][0]["asset_id"], scenario.alpha_id);
    assert_eq!(plan["keep"][0]["name"], "alpha-skill");
    assert_eq!(plan["mount"][0]["asset_id"], scenario.beta_id);
    assert_eq!(plan["mount"][0]["name"], "beta-skill");
    assert_eq!(plan["unmount"][0]["asset_id"], scenario.delta_id);
    assert_eq!(plan["unmount"][0]["name"], "delta-skill");
    assert_eq!(plan["skipped"][0]["asset_id"], scenario.gamma_id);
    assert_eq!(plan["skipped"][0]["name"], "gamma-skill");
    assert!(
        plan["skipped"][0]["reason"]
            .as_str()
            .expect("skip reason")
            .contains("occupied"),
        "unexpected skipped reason: {}",
        plan["skipped"][0]
    );

    // 多分组并集去重后的有效分组与选中技能集合。
    let mut plan_group_ids = plan["group_ids"]
        .as_array()
        .expect("group_ids")
        .iter()
        .map(|item| item.as_str().expect("group id").to_string())
        .collect::<Vec<_>>();
    plan_group_ids.sort();
    let mut expected_groups = vec![scenario.group_one.clone(), scenario.group_two.clone()];
    expected_groups.sort();
    assert_eq!(plan_group_ids, expected_groups);
    let mut selected = plan["selected_skill_ids"]
        .as_array()
        .expect("selected_skill_ids")
        .iter()
        .map(|item| item.as_str().expect("asset id").to_string())
        .collect::<Vec<_>>();
    selected.sort();
    let mut expected_selected = vec![
        scenario.alpha_id.clone(),
        scenario.beta_id.clone(),
        scenario.gamma_id.clone(),
    ];
    expected_selected.sort();
    assert_eq!(selected, expected_selected);

    let summaries = plan["groups"].as_array().expect("group summaries");
    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries[0]["group_id"], scenario.group_one);
    assert_eq!(summaries[0]["group_name"], "Group One");
    assert_eq!(summaries[0]["member_count"], 2);
    assert_eq!(summaries[1]["group_id"], scenario.group_two);
    assert_eq!(summaries[1]["group_name"], "Group Two");
    assert_eq!(summaries[1]["member_count"], 2);

    // 预览零副作用：文件系统与 asset_mounts 均保持不变。
    assert_eq!(dir_entries(target), before_entries);
    assert_eq!(asset_mount_states(sandbox), before_mounts);
    assert!(!target.join("beta-skill").exists());

    // 同时传入 --dry-run 与 --yes 仍只做只读预览。
    let dry_run = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "--dry-run",
        "--yes",
    ]);
    assert_eq!(dry_run["dry_run"], true);
    assert_eq!(dry_run["applied"], false);
    assert_eq!(dry_run["mount_count"], 1);
    assert_eq!(dry_run["statuses"], json!([]));
    assert_eq!(dir_entries(target), before_entries);
    assert_eq!(asset_mount_states(sandbox), before_mounts);

    // 表格模式输出可读计划，不打印裸 JSON。
    let table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "--profile",
        "custom-one",
    ]);
    for needle in [
        "Group switch plan",
        "Custom One",
        "custom-one",
        "Group One",
        "keep",
        "mount",
        "unmount",
        "skipped",
        "alpha-skill",
        "beta-skill",
        "gamma-skill",
        "delta-skill",
        "occupied",
        "Keep: 1",
        "Mount: 1",
        "Unmount: 1",
        "Skipped: 1",
    ] {
        assert!(
            table.contains(needle),
            "missing '{needle}' in switch plan table:\n{table}"
        );
    }
    assert!(
        !table.contains("\"ok\""),
        "table must not dump json:\n{table}"
    );
}

#[test]
fn group_switch_yes_converges_union_keep_mount_unmount_and_skipped() {
    let scenario = seed_switch_scenario();
    let sandbox = &scenario.sandbox;
    let target = &scenario.target;

    let applied = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "Group Two",
        "--profile",
        "Custom One",
        "--yes",
    ]);
    assert_eq!(applied["action"], "group_switch");
    assert_eq!(applied["dry_run"], false);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["profile_id"], "custom-one");
    assert_eq!(applied["profile_name"], "Custom One");
    assert_eq!(applied["keep_count"], 1);
    assert_eq!(applied["mount_count"], 1);
    assert_eq!(applied["unmount_count"], 1);
    assert_eq!(applied["skipped_count"], 1);
    assert_eq!(applied["error_count"], 0);
    assert!(applied["errors"].as_array().expect("errors").is_empty());
    assert_eq!(applied["keep"][0]["asset_id"], scenario.alpha_id);
    assert_eq!(applied["mount"][0]["asset_id"], scenario.beta_id);
    assert_eq!(applied["unmount"][0]["asset_id"], scenario.delta_id);
    assert_eq!(applied["skipped"][0]["asset_id"], scenario.gamma_id);

    // 收敛后的物理状态：alpha 交集保留、beta 新增挂载、delta 卸载、gamma 冲突跳过。
    let statuses = applied["statuses"].as_array().expect("statuses");
    assert_eq!(statuses.len(), 3);
    let status_of = |skill_name: &str| {
        statuses
            .iter()
            .find(|status| status["skill_name"] == skill_name)
            .unwrap_or_else(|| panic!("missing status for {skill_name}: {statuses:?}"))
    };
    assert_eq!(status_of("alpha-skill")["state"], "mounted");
    assert_eq!(status_of("beta-skill")["state"], "mounted");
    assert_eq!(status_of("delta-skill")["state"], "not_mounted");

    assert_eq!(
        dir_entries(target),
        vec![
            "alpha-skill".to_string(),
            "beta-skill".to_string(),
            "gamma-skill".to_string()
        ]
    );
    assert_symlink_to(
        &target.join("alpha-skill"),
        &scenario.source.join("alpha-skill"),
    );
    assert_symlink_to(
        &target.join("beta-skill"),
        &scenario.source.join("beta-skill"),
    );
    assert!(
        !target.join("delta-skill").exists(),
        "out-of-group managed mount must be unmounted"
    );
    assert!(
        !std::fs::symlink_metadata(target.join("gamma-skill"))
            .expect("conflict entry stays")
            .file_type()
            .is_symlink(),
        "conflicting target must remain untouched"
    );
    assert!(target.join("gamma-skill").join("foreign.txt").exists());

    let states = asset_mount_states(sandbox);
    assert_eq!(states.len(), 3, "unexpected mount rows: {states:?}");
    let enabled_of = |asset_id: &str| {
        states
            .iter()
            .find(|(asset, profile, _)| asset == asset_id && profile == "custom-one")
            .map(|(_, _, enabled)| *enabled)
    };
    assert_eq!(enabled_of(&scenario.alpha_id), Some(true));
    assert_eq!(enabled_of(&scenario.beta_id), Some(true));
    assert_eq!(enabled_of(&scenario.delta_id), Some(false));

    // 再次带 --yes 收敛保持幂等（keep 2 / mount 0 / unmount 0 / skipped 1）。
    let converged = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "--yes",
    ]);
    assert_eq!(converged["applied"], true);
    assert_eq!(converged["keep_count"], 2);
    assert_eq!(converged["mount_count"], 0);
    assert_eq!(converged["unmount_count"], 0);
    assert_eq!(converged["skipped_count"], 1);
    assert_eq!(converged["error_count"], 0);
    assert_eq!(converged["statuses"].as_array().expect("statuses").len(), 2);
    assert_eq!(dir_entries(target)[0], "alpha-skill");

    let applied_table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "switch",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "--yes",
    ]);
    assert!(
        applied_table.contains("Group switch result"),
        "{applied_table}"
    );
    assert!(applied_table.contains("Keep: 2"), "{applied_table}");
    assert!(applied_table.contains("Skipped: 1"), "{applied_table}");
    assert!(!applied_table.contains("\"ok\""), "{applied_table}");
}

#[test]
fn group_switch_same_name_conflict_rejects_preview_and_apply_atomically() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source_a = root.join("src-a");
    let source_b = root.join("src-b");
    write_skill(&source_a, "same-name", "Source A copy");
    write_skill(&source_a, "unique-skill", "Unique");
    write_skill(&source_b, "same-name", "Source B copy");
    write_skill(&source_b, "outside-skill", "Outside");
    add_source(&sandbox, "Source A", &source_a);
    add_source(&sandbox, "Source B", &source_b);
    scan_skills(&sandbox);
    let conflict_a = skill_id(&sandbox, "same-name", "Source A");
    let conflict_b = skill_id(&sandbox, "same-name", "Source B");
    create_group(
        &sandbox,
        "Conflict Group",
        &["Source A:same-name", "Source B:same-name", "unique-skill"],
    );
    let target = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    // 组外已挂载受管技能：若切换未原子拒绝会被卸载，这里用于验证零副作用。
    sandbox.run_json_ok(&["skill", "mount", "outside-skill", "--profile", "custom-one"]);
    let before_entries = dir_entries(&target);
    let before_mounts = asset_mount_states(&sandbox);

    let preview_args: Vec<&str> = vec![
        "skill",
        "group",
        "switch",
        "Conflict Group",
        "--profile",
        "custom-one",
    ];
    let dry_args: Vec<&str> = vec![
        "skill",
        "group",
        "switch",
        "Conflict Group",
        "--profile",
        "custom-one",
        "--dry-run",
    ];
    let apply_args: Vec<&str> = vec![
        "skill",
        "group",
        "switch",
        "Conflict Group",
        "--profile",
        "custom-one",
        "--yes",
    ];
    for args in [preview_args, dry_args, apply_args] {
        let failure = sandbox.run_failure_json(&args);
        assert_eq!(failure["error"]["code"], "NAME_CONFLICT");
        let conflicts = failure["error"]["details"]["conflicts"]
            .as_array()
            .expect("conflict details");
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["link_name"], "same-name");
        let members = conflicts[0]["members"]
            .as_array()
            .expect("conflict members");
        assert_eq!(members.len(), 2);
        let mut member_ids = members
            .iter()
            .map(|member| {
                member["asset_id"]
                    .as_str()
                    .expect("member asset_id")
                    .to_string()
            })
            .collect::<Vec<_>>();
        member_ids.sort();
        let mut expected_ids = vec![conflict_a.clone(), conflict_b.clone()];
        expected_ids.sort();
        assert_eq!(member_ids, expected_ids);
        let mut source_names = members
            .iter()
            .map(|member| {
                member["source_name"]
                    .as_str()
                    .expect("member source_name")
                    .to_string()
            })
            .collect::<Vec<_>>();
        source_names.sort();
        assert_eq!(source_names, vec!["Source A", "Source B"]);

        // 整批原子拒绝：无软链接增删、无挂载意图变更、无半成品。
        assert_eq!(dir_entries(&target), before_entries);
        assert_eq!(asset_mount_states(&sandbox), before_mounts);
        assert!(!target.join("unique-skill").exists());
        assert!(!target.join("same-name").exists());
        assert_symlink_to(
            &target.join("outside-skill"),
            &source_b.join("outside-skill"),
        );
    }

    // 未知分组 / 未知 Profile 在预览阶段即失败并返回稳定错误码。
    let missing_group = sandbox.run_failure_json(&[
        "skill",
        "group",
        "switch",
        "Missing Group",
        "--profile",
        "custom-one",
    ]);
    assert_eq!(missing_group["error"]["code"], "GROUP_NOT_FOUND");
    let missing_profile = sandbox.run_failure_json(&[
        "skill",
        "group",
        "switch",
        "Conflict Group",
        "--profile",
        "missing-profile",
    ]);
    assert_eq!(missing_profile["error"]["code"], "PROFILE_NOT_FOUND");
}

#[test]
fn skill_mounts_reports_four_states_and_combines_filters() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "mounted-skill", "Mounted");
    write_skill(&source, "idle-skill", "Idle");
    write_skill(&source, "conflict-skill", "Conflict");
    write_skill(&source, "broken-skill", "Broken");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let mounted_id = skill_id(&sandbox, "mounted-skill", "Local Source");
    let idle_id = skill_id(&sandbox, "idle-skill", "Local Source");
    let conflict_id = skill_id(&sandbox, "conflict-skill", "Local Source");
    let broken_id = skill_id(&sandbox, "broken-skill", "Local Source");
    let target = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    sandbox.run_json_ok(&["skill", "mount", "mounted-skill", "--profile", "custom-one"]);

    // conflict：目标路径被外部目录占用。
    let conflict_path = target.join("conflict-skill");
    std::fs::create_dir_all(&conflict_path).expect("create conflict dir");
    std::fs::write(conflict_path.join("foreign.txt"), "foreign").expect("write foreign file");
    // broken：悬空软链接。
    std::os::unix::fs::symlink(root.join("missing-source-dir"), target.join("broken-skill"))
        .expect("create dangling symlink");

    create_group(&sandbox, "Healthy Group", &["mounted-skill", "idle-skill"]);
    create_group(&sandbox, "Issue Group", &["conflict-skill", "broken-skill"]);

    let rows = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom-one"]);
    let rows = rows.as_array().expect("mounts data array");
    assert_eq!(rows.len(), 4, "rows: {rows:?}");

    let mounted = find_status(rows, "mounted-skill");
    assert_eq!(mounted["asset_id"], mounted_id);
    assert_eq!(mounted["skill_name"], "mounted-skill");
    assert_eq!(mounted["profile_id"], "custom-one");
    assert_eq!(mounted["profile_name"], "Custom One");
    assert_eq!(mounted["state"], "mounted");
    assert!(mounted["target_path"]
        .as_str()
        .expect("target_path")
        .contains("mounted-skill"));
    assert!(mounted["display_target_path"]
        .as_str()
        .expect("display_target_path")
        .contains("mounted-skill"));
    assert!(mounted["display_target_dir"]
        .as_str()
        .expect("display_target_dir")
        .contains("target-custom-one"));
    assert!(mounted["display_linked_source"]
        .as_str()
        .expect("display_linked_source")
        .contains("mounted-skill"));

    let idle = find_status(rows, "idle-skill");
    assert_eq!(idle["asset_id"], idle_id);
    assert_eq!(idle["state"], "not_mounted");
    assert!(idle["display_linked_source"].is_null());
    assert_eq!(find_status(rows, "conflict-skill")["asset_id"], conflict_id);
    assert_eq!(find_status(rows, "conflict-skill")["state"], "conflict");
    assert_eq!(find_status(rows, "broken-skill")["asset_id"], broken_id);
    assert_eq!(find_status(rows, "broken-skill")["state"], "broken");

    // --issues-only 仅保留 conflict / broken。
    let issues = sandbox.run_json_ok(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--issues-only",
    ]);
    let issue_rows = issues.as_array().expect("issue rows");
    assert_eq!(issue_rows.len(), 2);
    let mut issue_states = issue_rows
        .iter()
        .map(|row| row["state"].as_str().expect("state").to_string())
        .collect::<Vec<_>>();
    issue_states.sort();
    assert_eq!(issue_states, vec!["broken", "conflict"]);

    // --skill 可重复并在同类别内 OR。
    let by_skill = sandbox.run_json_ok(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--skill",
        "mounted-skill",
        "--skill",
        "idle-skill",
    ]);
    let by_skill_rows = by_skill.as_array().expect("skill filtered rows");
    assert_eq!(by_skill_rows.len(), 2);
    assert!(by_skill_rows
        .iter()
        .all(|row| row["profile_id"] == "custom-one"));

    // --group 解析分组解析后成员并集。
    let by_group = sandbox.run_json_ok(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--group",
        "Issue Group",
    ]);
    let by_group_rows = by_group.as_array().expect("group filtered rows");
    assert_eq!(by_group_rows.len(), 2);
    assert!(by_group_rows
        .iter()
        .all(|row| row["state"] == "conflict" || row["state"] == "broken"));

    // 不同类别筛选为 AND 语义。
    let combined = sandbox.run_json_ok(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--group",
        "Healthy Group",
        "--skill",
        "mounted-skill",
    ]);
    let combined_rows = combined.as_array().expect("combined rows");
    assert_eq!(combined_rows.len(), 1);
    assert_eq!(combined_rows[0]["skill_name"], "mounted-skill");

    let combined_empty = sandbox.run_json_ok(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--group",
        "Healthy Group",
        "--issues-only",
    ]);
    assert!(combined_empty.as_array().expect("empty rows").is_empty());

    // Profile 引用解析别名（不区分大小写名称）。
    let alias = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom one"]);
    assert_eq!(alias.as_array().expect("alias rows").len(), 4);

    // 表格模式输出可读摘要且不打印裸 JSON。
    let table = sandbox.run_table_stdout(&["skill", "mounts", "--profile", "custom-one"]);
    for needle in [
        "Profile",
        "Skill",
        "State",
        "Target Path",
        "Linked Source",
        "Custom One",
        "mounted-skill",
        "idle-skill",
        "conflict-skill",
        "broken-skill",
        "mounted",
        "not_mounted",
        "conflict",
        "broken",
        "Total: 4 mount statuses",
        "2 issues",
    ] {
        assert!(
            table.contains(needle),
            "missing '{needle}' in mounts table:\n{table}"
        );
    }
    assert!(
        !table.contains("\"ok\""),
        "table must not dump json:\n{table}"
    );

    let empty_table = sandbox.run_table_stdout(&[
        "skill",
        "mounts",
        "--profile",
        "custom-one",
        "--group",
        "Healthy Group",
        "--issues-only",
    ]);
    assert!(
        empty_table.contains("No mount statuses found."),
        "{empty_table}"
    );

    // 未知筛选引用返回稳定错误码。
    let unknown_profile =
        sandbox.run_failure_json(&["skill", "mounts", "--profile", "missing-profile"]);
    assert_eq!(unknown_profile["error"]["code"], "PROFILE_NOT_FOUND");
    let unknown_skill = sandbox.run_failure_json(&["skill", "mounts", "--skill", "missing-skill"]);
    assert_eq!(unknown_skill["error"]["code"], "SKILL_NOT_FOUND");
    let unknown_group = sandbox.run_failure_json(&["skill", "mounts", "--group", "missing-group"]);
    assert_eq!(unknown_group["error"]["code"], "GROUP_NOT_FOUND");

    // 未筛选时覆盖全部持久化 Profile（含默认 Profile），但只返回 Skill 资产行。
    let all = sandbox.run_json_ok(&["skill", "mounts"]);
    let all_rows = all.as_array().expect("all rows");
    assert!(
        all_rows.len() > 4,
        "expected persisted default profiles in unfiltered mounts: {all_rows:?}"
    );
    assert!(all_rows.iter().all(|row| [
        "mounted-skill",
        "idle-skill",
        "conflict-skill",
        "broken-skill"
    ]
    .contains(&row["skill_name"].as_str().expect("skill_name"))));
}

#[test]
fn skill_mounts_refresh_persists_mount_snapshot() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let alpha_id = skill_id(&sandbox, "alpha-skill", "Local Source");
    let beta_id = skill_id(&sandbox, "beta-skill", "Local Source");
    let target = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");

    // alpha：DB 仍启用，但物理软链接被移除 -> 普通扫描显示 not_mounted 且不改库。
    sandbox.run_json_ok(&["skill", "mount", "alpha-skill", "--profile", "custom-one"]);
    std::fs::remove_file(target.join("alpha-skill")).expect("remove alpha symlink");
    // beta：物理软链接正确存在但 DB 无挂载记录 -> 普通扫描显示 mounted。
    std::os::unix::fs::symlink(source.join("beta-skill"), target.join("beta-skill"))
        .expect("create beta symlink");

    let before = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom-one"]);
    let before_rows = before.as_array().expect("before rows");
    assert_eq!(before_rows.len(), 2);
    assert_eq!(
        find_status(before_rows, "alpha-skill")["state"],
        "not_mounted"
    );
    assert_eq!(find_status(before_rows, "beta-skill")["state"], "mounted");
    let before_states = asset_mount_states(&sandbox);
    assert!(before_states
        .iter()
        .any(|(asset, profile, enabled)| asset == &alpha_id
            && profile == "custom-one"
            && *enabled));
    assert!(!before_states
        .iter()
        .any(|(asset, profile, _)| asset == &beta_id && profile == "custom-one"));

    // 再次普通扫描仍为零写入。
    let again = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom-one"]);
    assert_eq!(again.as_array().expect("again rows").len(), 2);
    assert_eq!(asset_mount_states(&sandbox), before_states);

    // --refresh 主动巡检并回写快照：禁用幽灵挂载、登记已检测到的真实挂载。
    let refreshed =
        sandbox.run_json_ok(&["skill", "mounts", "--refresh", "--profile", "custom-one"]);
    let refreshed_rows = refreshed.as_array().expect("refreshed rows");
    assert_eq!(refreshed_rows.len(), 2);
    assert_eq!(
        find_status(refreshed_rows, "alpha-skill")["state"],
        "not_mounted"
    );
    assert_eq!(
        find_status(refreshed_rows, "beta-skill")["state"],
        "mounted"
    );
    let after_states = asset_mount_states(&sandbox);
    assert!(
        after_states
            .iter()
            .any(|(asset, profile, enabled)| asset == &alpha_id
                && profile == "custom-one"
                && !*enabled),
        "refresh must disable stale enabled mount row: {after_states:?}"
    );
    assert!(
        after_states
            .iter()
            .any(|(asset, profile, enabled)| asset == &beta_id
                && profile == "custom-one"
                && *enabled),
        "refresh must persist detected physical mount: {after_states:?}"
    );
    assert_symlink_to(&target.join("beta-skill"), &source.join("beta-skill"));
}

#[test]
fn group_switch_rejects_disabled_groups_before_preview_or_apply() {
    let scenario = seed_switch_scenario();
    let sandbox = &scenario.sandbox;
    let disabled = sandbox.run_json_ok(&["skill", "group", "update", "Group Two", "--disabled"]);
    assert_eq!(disabled["group"]["enabled"], false);

    let before_entries = dir_entries(&scenario.target);
    let before_mounts = asset_mount_states(sandbox);
    for args in [
        vec![
            "skill",
            "group",
            "switch",
            "Group Two",
            "--profile",
            "custom-one",
        ],
        vec![
            "skill",
            "group",
            "switch",
            "Group One",
            "Group Two",
            "--profile",
            "custom-one",
        ],
        vec![
            "skill",
            "group",
            "switch",
            "Group Two",
            "--profile",
            "custom-one",
            "--yes",
        ],
    ] {
        let failure = sandbox.run_failure_json(&args);
        assert_eq!(failure["error"]["code"], "INVALID_PARAMETER");
        let message = failure["error"]["message"].as_str().expect("message");
        assert!(
            message.contains("asset group is disabled: Group Two"),
            "unexpected error: {message}"
        );
    }
    assert_eq!(dir_entries(&scenario.target), before_entries);
    assert_eq!(asset_mount_states(sandbox), before_mounts);
}

#[test]
fn group_switch_replaces_same_named_skill_across_sources_in_one_pass() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let alpha_root = root.join("src-alpha");
    let beta_root = root.join("src-beta");
    write_skill(&alpha_root, "tdd", "Mattpocock TDD");
    write_skill(&alpha_root, "grilling", "Mattpocock grilling");
    write_skill(&beta_root, "tdd", "pstack TDD");
    write_skill(&beta_root, "figure-it-out", "pstack figure-it-out");
    add_source(&sandbox, "Mattpocock", &alpha_root);
    add_source(&sandbox, "pstack", &beta_root);
    scan_skills(&sandbox);

    let target = seed_mountable_profile(&sandbox, root, "custom-switch", "Custom Switch");
    let matt_tdd = skill_id(&sandbox, "tdd", "Mattpocock");
    let pstack_tdd = skill_id(&sandbox, "tdd", "pstack");
    create_group(&sandbox, "Matt Core", &[&matt_tdd, "grilling"]);
    create_group(&sandbox, "pstack Full", &[&pstack_tdd, "figure-it-out"]);

    let mount = sandbox.run_json_ok(&[
        "skill",
        "group",
        "mount",
        "Matt Core",
        "--profile",
        "custom-switch",
    ]);
    assert_eq!(mount["updated_count"], 2);
    assert_symlink_to(&target.join("tdd"), &alpha_root.join("tdd"));

    // Preview must plan unmount of Mattpocock:tdd and mount of pstack:tdd with zero skipped items.
    let plan = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "pstack Full",
        "--profile",
        "custom-switch",
    ]);
    assert_eq!(plan["mount_count"], 2);
    assert_eq!(plan["unmount_count"], 2);
    assert_eq!(plan["skipped_count"], 0, "unexpected skipped: {plan}");

    // Single-pass --yes switch must swap tdd symlink cleanly to pstack/tdd.
    let applied = sandbox.run_json_ok(&[
        "skill",
        "group",
        "switch",
        "pstack Full",
        "--profile",
        "custom-switch",
        "--yes",
    ]);
    assert_eq!(applied["error_count"], 0, "unexpected errors: {applied}");
    assert_symlink_to(&target.join("tdd"), &beta_root.join("tdd"));
    assert_symlink_to(
        &target.join("figure-it-out"),
        &beta_root.join("figure-it-out"),
    );
    assert!(!target.join("grilling").exists());
}
