//! #464 `aiwc skill list` 过滤/投影与 `aiwc profile list` 真值化端到端契约。
//!
//! 全部通过隔离临时 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH` 驱动真实
//! `aiwc` 二进制；分组与自定义 Profile 通过直接写入同一临时 SQLite 数据库预置
//!（这些写命令由后续工单接入 CLI）。

use assert_cmd::Command;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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

    fn run_json_ok(&self, args: &[&str]) -> Value {
        let output = self
            .command(args)
            .args(["--format", "json"])
            .output()
            .expect("run aiwc");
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
        let output = self
            .command(args)
            .args(["--format", "json"])
            .output()
            .expect("run aiwc");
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

fn add_source(sandbox: &Sandbox, name: &str, root: &Path) -> String {
    let data = sandbox.run_json_ok(&[
        "source",
        "add",
        "--path",
        root.to_str().expect("utf8 source root"),
        "--name",
        name,
        "--kind",
        "skill",
    ]);
    data["source"]["id"]
        .as_str()
        .expect("source add returns source.id")
        .to_string()
}

fn scan_skills(sandbox: &Sandbox) {
    let data = sandbox.run_json_ok(&["source", "scan", "--kind", "skill"]);
    assert!(data.is_array(), "scan returns asset list: {data}");
}

fn seed_group(sandbox: &Sandbox, group_id: &str, name: &str, member_asset_id: &str) {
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
            "INSERT INTO skill_groups (id, name, description, color, display_icon, icon_svg, enabled, sort_order, rules_json, created_at, updated_at) \
             VALUES (?1, ?2, NULL, '#10b981', NULL, NULL, 1, 0, ?3, ?4, ?4)",
        )
        .bind(group_id)
        .bind(name)
        .bind(r#"{"source_ids":[],"relative_path_globs":[],"name_contains":null}"#)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset group");
        sqlx::query(
            "INSERT INTO skill_group_members (group_id, skill_id, created_at) VALUES (?1, ?2, ?3)",
        )
        .bind(group_id)
        .bind(member_asset_id)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset group member");
    });
}

fn rename_group(sandbox: &Sandbox, group_id: &str, name: &str) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url)
            .await
            .expect("connect isolated sqlite db");
        sqlx::query("UPDATE skill_groups SET name = ?1 WHERE id = ?2")
            .bind(name)
            .bind(group_id)
            .execute(&pool)
            .await
            .expect("rename asset group");
    });
}

fn seed_custom_profile(
    sandbox: &Sandbox,
    id: &str,
    name: &str,
    enabled: bool,
    strategy: &str,
    target_path: &str,
) {
    let payload = json!({
        "id": id,
        "name": name,
        "app_kind": "custom",
        "target_provider_id": "custom",
        "target_paths": [target_path],
        "supported_kinds": ["skill"],
        "deployment_strategy": strategy,
        "enabled": enabled,
        "include": {"kinds": ["skill"], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "exclude": {"kinds": [], "tags": [], "groups": [], "sources": [], "path_patterns": []},
        "safety": {"allow_remove": false, "allow_overwrite": false}
    })
    .to_string();
    let column_strategy = match strategy {
        "copy_to_target" | "copy" => "copy_to_target",
        "manifest_reference" | "config_merge" => "manifest_reference",
        _ => "symlink_to_source",
    };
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
             ) VALUES (?1, ?2, 'custom', ?3, ?4, ?5, 0, 0, ?6, ?7, ?7)",
        )
        .bind(id)
        .bind(name)
        .bind(column_strategy)
        .bind(target_path)
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(payload)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert custom profile");
    });
}

fn seed_mount(sandbox: &Sandbox, asset_id: &str, profile_id: &str) {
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
            "INSERT INTO skill_mounts (skill_id, target_id, enabled, created_at, updated_at) \
             VALUES (?1, ?2, 1, ?3, ?3)",
        )
        .bind(asset_id)
        .bind(profile_id)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset mount");
    });
}

fn find_skill<'a>(data: &'a Value, name: &str, source_name: &str) -> &'a Value {
    data.as_array()
        .expect("skill list data array")
        .iter()
        .find(|record| record["name"] == name && record["source_name"] == source_name)
        .unwrap_or_else(|| panic!("missing skill {name} from {source_name} in {data}"))
}

fn skill_keys(data: &Value) -> Vec<(String, String)> {
    let mut keys = data
        .as_array()
        .expect("skill list data array")
        .iter()
        .filter_map(|record| {
            Some((
                record["name"].as_str()?.to_string(),
                record["source_name"].as_str()?.to_string(),
            ))
        })
        .collect::<Vec<_>>();
    keys.sort();
    keys
}

#[test]
fn skill_list_filters_and_projection_end_to_end() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let alpha_root = root.join("alpha-source");
    let beta_root = root.join("beta-source");
    write_skill(&alpha_root, "alpha-skill", "Alpha writing helper");
    write_skill(&alpha_root, "shared-name", "Shared alpha copy");
    write_skill(&beta_root, "beta-skill", "Beta research helper");
    write_skill(&beta_root, "shared-name", "Shared beta copy");

    let alpha_id = add_source(&sandbox, "Alpha Source", &alpha_root);
    let beta_id = add_source(&sandbox, "Beta Source", &beta_root);
    scan_skills(&sandbox);

    let all = sandbox.run_json_ok(&["skill", "list"]);
    let records = all.as_array().expect("skill list data array");
    assert_eq!(records.len(), 4, "unexpected skill records: {all}");

    let alpha = find_skill(&all, "alpha-skill", "Alpha Source");
    assert_eq!(alpha["source_id"], alpha_id);
    assert_eq!(alpha["name"], "alpha-skill");
    assert_eq!(alpha["description"], "Alpha writing helper");
    assert_eq!(alpha["id"].as_str().expect("id").len(), 64);
    assert!(alpha["display_path"]
        .as_str()
        .expect("display path")
        .contains("alpha-skill"));
    assert!(alpha["groups"].is_array());
    assert!(alpha["mounted_profiles"].is_array());
    assert!(find_skill(&all, "shared-name", "Beta Source")["source_id"] == beta_id);

    // `--source` 支持来源名称（不区分大小写）与来源 ID，多个取值 OR。
    let by_name = sandbox.run_json_ok(&["skill", "list", "--source", "alpha source"]);
    assert_eq!(
        skill_keys(&by_name),
        vec![
            ("alpha-skill".to_string(), "Alpha Source".to_string()),
            ("shared-name".to_string(), "Alpha Source".to_string()),
        ]
    );
    let by_multi =
        sandbox.run_json_ok(&["skill", "list", "--source", "Alpha Source", "Beta Source"]);
    assert_eq!(skill_keys(&by_multi).len(), 4);
    let by_both = sandbox.run_json_ok(&[
        "skill",
        "list",
        "--source",
        &alpha_id,
        "--source",
        "Beta Source",
    ]);
    assert_eq!(skill_keys(&by_both).len(), 4);
    assert!(by_both
        .as_array()
        .unwrap()
        .iter()
        .all(|record| record["source_id"] == alpha_id || record["source_id"] == beta_id));

    // `--query` 大小写不敏感匹配名称或描述。
    let by_query = sandbox.run_json_ok(&["skill", "list", "--query", "RESEARCH"]);
    assert_eq!(
        skill_keys(&by_query),
        vec![("beta-skill".to_string(), "Beta Source".to_string())]
    );

    // `--origin` 按来源类型过滤；本地临时目录来源为 local_folder。
    let by_origin = sandbox.run_json_ok(&["skill", "list", "--origin", "local_folder"]);
    assert_eq!(skill_keys(&by_origin), skill_keys(&all));
    let library_only = sandbox.run_json_ok(&["skill", "list", "--origin", "assetiweave_library"]);
    assert!(library_only.as_array().expect("array").is_empty());

    // 组合过滤为 AND 语义。
    let combined = sandbox.run_json_ok(&[
        "skill",
        "list",
        "--source",
        "Alpha Source",
        "--query",
        "writing",
    ]);
    assert_eq!(
        skill_keys(&combined),
        vec![("alpha-skill".to_string(), "Alpha Source".to_string())]
    );
    let combined_empty = sandbox.run_json_ok(&[
        "skill",
        "list",
        "--source",
        "Alpha Source",
        "--query",
        "research",
    ]);
    assert!(combined_empty.as_array().expect("array").is_empty());

    // `--group` 通过分组名称（不区分大小写）解析，并投影所属分组摘要。
    let alpha_asset_id = alpha["id"].as_str().expect("alpha id").to_string();
    seed_group(&sandbox, "grp-writing", "Writing Kit", &alpha_asset_id);
    let by_group = sandbox.run_json_ok(&["skill", "list", "--group", "writing kit"]);
    assert_eq!(
        skill_keys(&by_group),
        vec![("alpha-skill".to_string(), "Alpha Source".to_string())]
    );
    let grouped = &by_group.as_array().unwrap()[0];
    assert_eq!(grouped["groups"][0]["id"], "grp-writing");
    assert_eq!(grouped["groups"][0]["name"], "Writing Kit");
    let by_group_id = sandbox.run_json_ok(&["skill", "list", "--group", "grp-writing"]);
    assert_eq!(skill_keys(&by_group_id), skill_keys(&by_group));

    // 默认 Table 模式输出可读摘要表格，而不是裸 JSON。
    let table = sandbox.run_table_stdout(&["skill", "list"]);
    for header in ["Name", "Source", "Description", "Groups", "Mounts"] {
        assert!(
            table.contains(header),
            "missing header {header} in:\n{table}"
        );
    }
    assert!(table.contains("alpha-skill"));
    assert!(table.contains("Alpha Source"));
    assert!(table.contains("Writing Kit"));
    assert!(
        table.contains("Total: 4 skills"),
        "footer missing:\n{table}"
    );
    assert!(!table.contains("\"ok\""));
    let empty_table =
        sandbox.run_table_stdout(&["skill", "list", "--query", "no-such-keyword-xyz"]);
    assert!(empty_table.contains("No skills found in the catalog."));
}

#[test]
fn skill_list_rejects_unknown_and_ambiguous_references() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let first_root = root.join("dup-one");
    let second_root = root.join("dup-two");
    write_skill(&first_root, "dup-skill-one", "Dup one");
    write_skill(&second_root, "dup-skill-two", "Dup two");
    let first_id = add_source(&sandbox, "Dup Source", &first_root);
    let second_id = add_source(&sandbox, "Dup Source", &second_root);
    scan_skills(&sandbox);

    let unknown = sandbox.run_failure_json(&["skill", "list", "--source", "No Such Source"]);
    assert_eq!(unknown["error"]["code"], "SOURCE_NOT_FOUND");

    let ambiguous = sandbox.run_failure_json(&["skill", "list", "--source", "dup source"]);
    assert_eq!(ambiguous["error"]["code"], "AMBIGUOUS_SOURCE_REF");
    let message = ambiguous["error"]["message"]
        .as_str()
        .expect("error message");
    assert!(
        message.contains(&first_id),
        "message missing candidate id: {message}"
    );
    assert!(
        message.contains(&second_id),
        "message missing candidate id: {message}"
    );
    assert_eq!(
        ambiguous["error"]["details"]["candidates"]
            .as_array()
            .expect("candidates")
            .len(),
        2
    );

    let skills = sandbox.run_json_ok(&["skill", "list"]);
    let asset_id = find_skill(&skills, "dup-skill-one", "Dup Source")["id"]
        .as_str()
        .expect("asset id")
        .to_string();
    seed_group(&sandbox, "grp-a", "Dup Group", &asset_id);
    seed_group(&sandbox, "grp-b", "Duplicate Group", &asset_id);
    rename_group(&sandbox, "grp-b", "dup group");
    let ambiguous_group = sandbox.run_failure_json(&["skill", "list", "--group", "Dup Group"]);
    assert_eq!(ambiguous_group["error"]["code"], "AMBIGUOUS_GROUP_REF");
    let group_message = ambiguous_group["error"]["message"]
        .as_str()
        .expect("error message");
    assert!(group_message.contains("grp-a"), "{group_message}");
    assert!(group_message.contains("grp-b"), "{group_message}");

    let unknown_group = sandbox.run_failure_json(&["skill", "list", "--group", "nope"]);
    assert_eq!(unknown_group["error"]["code"], "GROUP_NOT_FOUND");
}

#[test]
fn profile_list_reads_persisted_profiles_with_custom_profile_and_mount_count() {
    let sandbox = Sandbox::new();

    // #487：只读命令不自动建库；先用可写命令初始化夹具并种入默认持久化 Profile。
    let _ = sandbox.run_json_ok(&["doctor"]);
    let defaults = sandbox.run_json_ok(&["profile", "list"]);
    let default_rows = defaults.as_array().expect("profile list data array");
    assert!(!default_rows.is_empty());
    let codex = default_rows
        .iter()
        .find(|row| row["id"] == "codex")
        .expect("default codex profile persisted");
    assert_eq!(codex["name"], "Codex");
    assert_eq!(codex["app_kind"], "codex");
    assert_eq!(codex["enabled"], true);
    assert_eq!(codex["deployment_strategy"], "symlink_to_source");
    assert!(!codex["display_target_paths"].as_array().unwrap().is_empty());
    assert_eq!(codex["mounted_skill_count"], 0);

    // 预置一个已启用自定义 Profile + 一个已挂载 Skill。
    let root = sandbox._dir.path().join("custom-src");
    write_skill(&root, "custom-skill", "Custom skill description");
    let _source_id = add_source(&sandbox, "Custom Source", &root);
    scan_skills(&sandbox);
    let skills = sandbox.run_json_ok(&["skill", "list", "--source", "Custom Source"]);
    let asset_id = skills.as_array().unwrap()[0]["id"]
        .as_str()
        .expect("custom skill asset id")
        .to_string();

    seed_custom_profile(
        &sandbox,
        "custom-team",
        "Team Custom",
        true,
        "copy_to_target",
        "~/team-skills",
    );
    seed_custom_profile(
        &sandbox,
        "custom-disabled",
        "Dormant Custom",
        false,
        "config_merge",
        "~/dormant-skills",
    );
    seed_mount(&sandbox, &asset_id, "custom-team");

    let data = sandbox.run_json_ok(&["profile", "list"]);
    let rows = data.as_array().expect("profile list data array");
    let custom = rows
        .iter()
        .find(|row| row["id"] == "custom-team")
        .expect("custom profile present");
    assert_eq!(custom["name"], "Team Custom");
    assert_eq!(custom["app_kind"], "custom");
    assert_eq!(custom["enabled"], true);
    assert_eq!(custom["deployment_strategy"], "copy_to_target");
    let paths = custom["display_target_paths"]
        .as_array()
        .expect("display paths");
    assert_eq!(paths.len(), 1);
    assert!(paths[0].as_str().unwrap().contains("team-skills"));
    assert_eq!(custom["mounted_skill_count"], 1);

    let dormant = rows
        .iter()
        .find(|row| row["id"] == "custom-disabled")
        .expect("disabled custom profile present");
    assert_eq!(dormant["enabled"], false);
    assert_eq!(dormant["deployment_strategy"], "config_merge");
    assert!(!dormant["display_target_paths"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(dormant["mounted_skill_count"], 0);

    // 默认 codex 仍在且计数不串扰。
    let codex_after = rows.iter().find(|row| row["id"] == "codex").unwrap();
    assert_eq!(codex_after["mounted_skill_count"], 0);

    // Table 模式可读摘要（不输出裸 JSON）。
    let table = sandbox.run_table_stdout(&["profile", "list"]);
    for header in [
        "Profile ID",
        "Name",
        "App Kind",
        "Enabled",
        "Deployment Strategy",
        "Display Target Paths",
        "Mounted Skills",
    ] {
        assert!(
            table.contains(header),
            "missing header {header} in:\n{table}"
        );
    }
    assert!(table.contains("Team Custom"));
    assert!(table.contains("custom-team"));
    assert!(table.contains("copy_to_target"));
    assert!(table.contains("team-skills"));
    assert!(table.contains("disabled"));
    assert!(
        table.contains(&format!("Total: {} target profiles", rows.len())),
        "footer:\n{table}"
    );
    assert!(!table.contains("\"ok\""));
}

// --- #465 / T04: batch mount/unmount, group mount/unmount, backup, delete ---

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

fn collect_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return files;
    };
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            files.extend(collect_files(&path));
        } else {
            files.push(path);
        }
    }
    files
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

fn seed_group_with_members(sandbox: &Sandbox, group_id: &str, name: &str, member_ids: &[&str]) {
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
            "INSERT INTO skill_groups (id, name, description, color, display_icon, icon_svg, enabled, sort_order, rules_json, created_at, updated_at) \
             VALUES (?1, ?2, NULL, '#10b981', NULL, NULL, 1, 0, ?3, ?4, ?4)",
        )
        .bind(group_id)
        .bind(name)
        .bind(r#"{"source_ids":[],"relative_path_globs":[],"name_contains":null}"#)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset group");
        for member_id in member_ids {
            sqlx::query(
                "INSERT INTO skill_group_members (group_id, skill_id, created_at) VALUES (?1, ?2, ?3)",
            )
            .bind(group_id)
            .bind(*member_id)
            .bind("2026-01-01T00:00:00Z")
            .execute(&pool)
            .await
            .expect("insert asset group member");
        }
    });
}

fn seed_mountable_profile(sandbox: &Sandbox, root: &Path, id: &str, name: &str) -> PathBuf {
    let target_dir = root.join(format!("target-{id}"));
    std::fs::create_dir_all(&target_dir).expect("create target dir");
    seed_custom_profile(
        sandbox,
        id,
        name,
        true,
        "symlink_to_source",
        target_dir.to_str().expect("utf8 target dir"),
    );
    target_dir
}

fn skill_id(sandbox: &Sandbox, name: &str, source_name: &str) -> String {
    let skills = sandbox.run_json_ok(&["skill", "list"]);
    find_skill(&skills, name, source_name)["id"]
        .as_str()
        .expect("skill asset id")
        .to_string()
}

#[test]
fn skill_mount_single_and_batch_across_profiles_with_dry_run() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let alpha_id = skill_id(&sandbox, "alpha-skill", "Local Source");
    let beta_id = skill_id(&sandbox, "beta-skill", "Local Source");
    let target_one = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let target_two = seed_mountable_profile(&sandbox, root, "custom-two", "Custom Two");

    // Legacy single-skill single-profile invocation keeps working.
    let single = sandbox.run_json_ok(&["skill", "mount", "alpha-skill", "--profile", "custom-one"]);
    assert_eq!(single["action"], "mount");
    assert_eq!(single["requested_count"], 1);
    assert_eq!(single["updated_count"], 1);
    assert_eq!(single["error_count"], 0);
    assert_symlink_to(&target_one.join("alpha-skill"), &source.join("alpha-skill"));
    assert_eq!(dir_entries(&target_one), vec!["alpha-skill"]);
    let states = asset_mount_states(&sandbox);
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].0, alpha_id);
    assert_eq!(states[0].1, "custom-one");
    assert!(states[0].2);

    // Table mode renders a readable plan/result, not raw JSON.
    let table =
        sandbox.run_table_stdout(&["skill", "unmount", "alpha-skill", "--profile", "custom-one"]);
    assert!(table.contains("Profile"), "table:\n{table}");
    assert!(table.contains("Skill"), "table:\n{table}");
    assert!(table.contains("State"), "table:\n{table}");
    assert!(table.contains("Unmount result"), "table:\n{table}");
    assert!(
        !table.contains("\"ok\""),
        "table must not dump json:\n{table}"
    );
    assert!(!target_one.join("alpha-skill").exists());

    // Batch dry-run previews four pairs without touching filesystem or DB.
    let preview = sandbox.run_json_ok(&[
        "skill",
        "mount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
        "custom-two",
        "--dry-run",
    ]);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["requested_count"], 4);
    assert_eq!(preview["updated_count"], 0);
    assert_eq!(preview["error_count"], 0);
    let preview_targets = preview["results"].as_array().expect("results array");
    assert_eq!(preview_targets.len(), 2);
    for target in preview_targets {
        let items = target["items"].as_array().expect("items array");
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item["state"] == "not_mounted"));
        assert!(items.iter().all(|item| item["mount_enabled"].is_null()));
    }
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox)
        .iter()
        .all(|(_, _, enabled)| !*enabled));

    // Real batch mount creates single-layer direct symlinks on both profiles.
    let applied = sandbox.run_json_ok(&[
        "skill",
        "mount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
        "custom-two",
    ]);
    assert_eq!(applied["requested_count"], 4);
    assert_eq!(applied["updated_count"], 4);
    assert_eq!(applied["error_count"], 0);
    for target_dir in [&target_one, &target_two] {
        assert_eq!(
            dir_entries(target_dir),
            vec!["alpha-skill".to_string(), "beta-skill".to_string()]
        );
        for skill in ["alpha-skill", "beta-skill"] {
            assert_symlink_to(&target_dir.join(skill), &source.join(skill));
        }
    }
    let states = asset_mount_states(&sandbox);
    assert_eq!(states.len(), 4);
    assert!(states.iter().all(|(_, _, enabled)| *enabled));
    assert!(states
        .iter()
        .any(|(asset, profile, _)| asset == &alpha_id && profile == "custom-one"));
    assert!(states
        .iter()
        .any(|(asset, profile, _)| asset == &beta_id && profile == "custom-two"));

    let table =
        sandbox.run_table_stdout(&["skill", "mount", "alpha-skill", "--profile", "custom-one"]);
    assert!(table.contains("Mount result"), "table:\n{table}");
    assert!(
        table.contains("Requested: 1  Updated: 1  Errors: 0"),
        "table:\n{table}"
    );
    assert!(!table.contains("\"ok\""));

    // Explicit batch unmount previews then removes without --yes gate.
    let unmount_preview = sandbox.run_json_ok(&[
        "skill",
        "unmount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
        "custom-two",
        "--dry-run",
    ]);
    assert_eq!(unmount_preview["action"], "unmount");
    assert_eq!(unmount_preview["requested_count"], 4);
    assert_eq!(unmount_preview["updated_count"], 0);
    assert_eq!(dir_entries(&target_one).len(), 2);
    let unmounted = sandbox.run_json_ok(&[
        "skill",
        "unmount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
        "custom-two",
    ]);
    assert_eq!(unmounted["requested_count"], 4);
    assert_eq!(unmounted["updated_count"], 4);
    assert_eq!(unmounted["error_count"], 0);
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox)
        .iter()
        .all(|(_, _, enabled)| !*enabled));
}

#[test]
fn skill_mount_same_name_conflict_rejects_atomically() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source_a = root.join("src-a");
    let source_b = root.join("src-b");
    write_skill(&source_a, "same-name", "Source A copy");
    write_skill(&source_a, "unique-skill", "Unique");
    write_skill(&source_b, "same-name", "Source B copy");
    add_source(&sandbox, "Source A", &source_a);
    add_source(&sandbox, "Source B", &source_b);
    scan_skills(&sandbox);
    let target_one = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let target_two = seed_mountable_profile(&sandbox, root, "custom-two", "Custom Two");

    for dry_run in [false, true] {
        let mut args = vec![
            "skill",
            "mount",
            "Source A:same-name",
            "Source B:same-name",
            "unique-skill",
            "--profile",
            "custom-one",
            "custom-two",
        ];
        if dry_run {
            args.push("--dry-run");
        }
        let failure = sandbox.run_failure_json(&args);
        assert_eq!(failure["error"]["code"], "NAME_CONFLICT");
        let conflicts = failure["error"]["details"]["conflicts"]
            .as_array()
            .expect("conflict details");
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["link_name"], "same-name");
        let members = conflicts[0]["members"].as_array().expect("members");
        assert_eq!(members.len(), 2);
        assert!(dir_entries(&target_one).is_empty());
        assert!(dir_entries(&target_two).is_empty());
        assert!(asset_mount_states(&sandbox).is_empty());
    }
}

#[test]
fn skill_unmount_all_gates_conflicts_and_clears_profiles() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let target_one = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let target_two = seed_mountable_profile(&sandbox, root, "custom-two", "Custom Two");
    sandbox.run_json_ok(&[
        "skill",
        "mount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
        "custom-two",
    ]);

    // `--all` without `--yes` must fail validation and leave everything intact.
    let failure =
        sandbox.run_failure_json(&["skill", "unmount", "--all", "--profile", "custom-one"]);
    assert_eq!(failure["error"]["code"], "INVALID_PARAMETER");
    assert!(failure["error"]["message"]
        .as_str()
        .expect("message")
        .contains("--yes"));
    assert_eq!(dir_entries(&target_one).len(), 2);

    // `--all` is mutually exclusive with explicit skill references (clap).
    let output = sandbox
        .command(&[
            "skill",
            "unmount",
            "alpha-skill",
            "--all",
            "--profile",
            "custom-one",
            "--yes",
        ])
        .output()
        .expect("run aiwc");
    assert!(
        !output.status.success(),
        "clap must reject --all + explicit refs"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--all") || stderr.contains("cannot be used with"),
        "unexpected stderr: {stderr}"
    );
    assert_eq!(dir_entries(&target_one).len(), 2);

    // Dry-run preview works without `--yes` and does not remove symlinks.
    let preview = sandbox.run_json_ok(&[
        "skill",
        "unmount",
        "--all",
        "--profile",
        "custom-one",
        "custom-two",
        "--dry-run",
    ]);
    assert_eq!(preview["action"], "unmount_all");
    assert_eq!(preview["requested_count"], 4);
    assert_eq!(preview["updated_count"], 0);
    assert_eq!(preview["error_count"], 0);
    assert_eq!(dir_entries(&target_one).len(), 2);
    assert_eq!(dir_entries(&target_two).len(), 2);

    // `--all --yes` clears every enabled managed mount on both profiles.
    let cleared = sandbox.run_json_ok(&[
        "skill",
        "unmount",
        "--all",
        "--profile",
        "custom-one",
        "custom-two",
        "--yes",
    ]);
    assert_eq!(cleared["requested_count"], 4);
    assert_eq!(cleared["updated_count"], 4);
    assert_eq!(cleared["error_count"], 0);
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox)
        .iter()
        .all(|(_, _, enabled)| !*enabled));
}

#[test]
fn skill_group_mount_and_unmount_multi_group_multi_profile() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    write_skill(&source, "gamma-skill", "Gamma");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let alpha_id = skill_id(&sandbox, "alpha-skill", "Local Source");
    let beta_id = skill_id(&sandbox, "beta-skill", "Local Source");
    let gamma_id = skill_id(&sandbox, "gamma-skill", "Local Source");
    seed_group_with_members(&sandbox, "grp-one", "Group One", &[&alpha_id]);
    seed_group_with_members(&sandbox, "grp-two", "Group Two", &[&alpha_id, &beta_id]);
    let target_one = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let target_two = seed_mountable_profile(&sandbox, root, "custom-two", "Custom Two");

    // Dry-run union preview by group names: alpha + beta deduped across both groups.
    let preview = sandbox.run_json_ok(&[
        "skill",
        "group",
        "mount",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "custom-two",
        "--dry-run",
    ]);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["requested_count"], 4);
    assert_eq!(preview["updated_count"], 0);
    assert_eq!(preview["error_count"], 0);
    let groups = preview["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["group_name"], "Group One");
    assert_eq!(groups[0]["member_count"], 1);
    assert_eq!(groups[1]["group_name"], "Group Two");
    assert_eq!(groups[1]["member_count"], 2);
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox).is_empty());

    // Real union mount.
    let mounted = sandbox.run_json_ok(&[
        "skill",
        "group",
        "mount",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "custom-two",
    ]);
    assert_eq!(mounted["requested_count"], 4);
    assert_eq!(mounted["updated_count"], 4);
    assert_eq!(mounted["error_count"], 0);
    for target_dir in [&target_one, &target_two] {
        assert_eq!(
            dir_entries(target_dir),
            vec!["alpha-skill".to_string(), "beta-skill".to_string()]
        );
        for skill in ["alpha-skill", "beta-skill"] {
            assert_symlink_to(&target_dir.join(skill), &source.join(skill));
        }
    }
    let states = asset_mount_states(&sandbox);
    assert_eq!(states.len(), 4);
    assert!(states.iter().all(|(_, _, enabled)| *enabled));
    assert!(states.iter().all(|(asset, _, _)| asset != &gamma_id));

    // `group unmount` without `--yes` refuses destructive write.
    let failure = sandbox.run_failure_json(&[
        "skill",
        "group",
        "unmount",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
    ]);
    assert_eq!(failure["error"]["code"], "INVALID_PARAMETER");
    assert!(failure["error"]["message"]
        .as_str()
        .expect("message")
        .contains("--yes"));
    assert_eq!(dir_entries(&target_one).len(), 2);

    // Dry-run preview does not require --yes and keeps symlinks.
    let preview_unmount = sandbox.run_json_ok(&[
        "skill",
        "group",
        "unmount",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "custom-two",
        "--dry-run",
    ]);
    assert_eq!(preview_unmount["action"], "group_unmount");
    assert_eq!(preview_unmount["requested_count"], 4);
    assert_eq!(preview_unmount["updated_count"], 0);
    assert_eq!(dir_entries(&target_one).len(), 2);

    // `--yes` unmounts the union from both profiles.
    let unmounted = sandbox.run_json_ok(&[
        "skill",
        "group",
        "unmount",
        "Group One",
        "Group Two",
        "--profile",
        "custom-one",
        "custom-two",
        "--yes",
    ]);
    assert_eq!(unmounted["requested_count"], 4);
    assert_eq!(unmounted["updated_count"], 4);
    assert_eq!(unmounted["error_count"], 0);
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox)
        .iter()
        .all(|(_, _, enabled)| !*enabled));

    // Table mode renders readable group plan.
    let table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "mount",
        "Group One",
        "--profile",
        "custom-one",
        "--dry-run",
    ]);
    assert!(
        table.contains("Group mount plan (dry-run)"),
        "table:\n{table}"
    );
    assert!(table.contains("Group One"), "table:\n{table}");
    assert!(table.contains("Skill"), "table:\n{table}");
    assert!(
        !table.contains("\"ok\""),
        "table must not dump json:\n{table}"
    );
}

#[test]
fn skill_group_mount_same_name_conflict_rejects_union_atomically() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source_a = root.join("src-a");
    let source_b = root.join("src-b");
    write_skill(&source_a, "same-name", "Source A copy");
    write_skill(&source_b, "same-name", "Source B copy");
    add_source(&sandbox, "Source A", &source_a);
    add_source(&sandbox, "Source B", &source_b);
    scan_skills(&sandbox);
    let id_a = skill_id(&sandbox, "same-name", "Source A");
    let id_b = skill_id(&sandbox, "same-name", "Source B");
    seed_group_with_members(&sandbox, "grp-conflict-a", "Conflict One", &[&id_a]);
    seed_group_with_members(&sandbox, "grp-conflict-b", "Conflict Two", &[&id_b]);
    let target_one = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let target_two = seed_mountable_profile(&sandbox, root, "custom-two", "Custom Two");

    let failure = sandbox.run_failure_json(&[
        "skill",
        "group",
        "mount",
        "Conflict One",
        "Conflict Two",
        "--profile",
        "custom-one",
        "custom-two",
    ]);
    assert_eq!(failure["error"]["code"], "NAME_CONFLICT");
    let conflicts = failure["error"]["details"]["conflicts"]
        .as_array()
        .expect("conflict details");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["link_name"], "same-name");
    assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);
    assert!(dir_entries(&target_one).is_empty());
    assert!(dir_entries(&target_two).is_empty());
    assert!(asset_mount_states(&sandbox).is_empty());
}

#[test]
fn skill_backup_batch_and_delete_gates() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);

    // Batch backup resolves friendly refs and copies both skills into the library.
    let backed = sandbox.run_json_ok(&["skill", "backup", "alpha-skill", "beta-skill"]);
    assert_eq!(backed["requested_count"], 2);
    assert_eq!(backed["backed_up_count"], 2);
    let items = backed["items"].as_array().expect("backup items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["requested_ref"], "alpha-skill");
    assert_eq!(items[0]["name"], "alpha-skill");
    assert!(items.iter().all(|item| item["backup_state"] == "backed_up"));
    assert!(items
        .iter()
        .all(|item| item["display_backup_path"].as_str().is_some()));
    // Backup copies are physically present under the isolated home backup root.
    let backup_root = sandbox.home.join("skills");
    let backup_skill_md = collect_files(&backup_root)
        .into_iter()
        .filter(|path| path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md"))
        .map(|path| path.to_string_lossy().to_string())
        .collect::<Vec<_>>();
    assert!(
        backup_skill_md
            .iter()
            .any(|path| path.contains("alpha-skill")),
        "missing alpha-skill backup under {}: {backup_skill_md:?}",
        backup_root.display()
    );
    assert!(
        backup_skill_md
            .iter()
            .any(|path| path.contains("beta-skill")),
        "missing beta-skill backup under {}: {backup_skill_md:?}",
        backup_root.display()
    );
    let table = sandbox.run_table_stdout(&["skill", "backup", "alpha-skill"]);
    assert!(table.contains("Name"), "table:\n{table}");
    assert!(table.contains("Backed up: 1"), "table:\n{table}");
    assert!(!table.contains("\"ok\""));

    // Import a fresh skill into the library so delete gates can be verified.
    let import_dir = root.join("import-src");
    write_skill(root, "lib-skill", "Library skill");
    std::fs::rename(root.join("lib-skill"), &import_dir).expect("move skill dir");
    let imported = sandbox.run_json_ok(&[
        "skill",
        "import",
        "--from",
        import_dir.to_str().expect("utf8 import dir"),
        "--name",
        "lib-skill",
    ]);
    let lib_id = imported["asset"]["id"]
        .as_str()
        .expect("imported asset id")
        .to_string();

    // Dry-run preview works without --yes and resolves profile aliases to
    // canonical persisted profile ids; unknown profiles fail cleanly.
    let preview = sandbox.run_json_ok(&["skill", "delete", "lib-skill", "--dry-run"]);
    assert_eq!(preview["dry_run"], true);
    let profile_preview = sandbox.run_json_ok(&[
        "skill",
        "delete",
        "lib-skill",
        "--dry-run",
        "--profile",
        "Codex",
    ]);
    assert_eq!(profile_preview["dry_run"], true);
    assert_eq!(profile_preview["deleted"], false);
    let missing_profile = sandbox.run_failure_json(&[
        "skill",
        "delete",
        "lib-skill",
        "--dry-run",
        "--profile",
        "missing-profile",
    ]);
    assert_eq!(missing_profile["error"]["code"], "PROFILE_NOT_FOUND");
    assert_eq!(preview["deleted"], false);
    assert_eq!(preview["asset_id"], lib_id);
    assert_eq!(preview["asset_name"], "lib-skill");
    assert_eq!(preview["enabled_mounts"].as_array().unwrap().len(), 0);

    // Without --yes deletion is rejected.
    let failure = sandbox.run_failure_json(&["skill", "delete", "lib-skill"]);
    assert_eq!(failure["error"]["code"], "INVALID_PARAMETER");
    assert!(failure["error"]["message"]
        .as_str()
        .expect("message")
        .contains("--yes"));
    let library_after = sandbox.run_json_ok(&["skill", "list", "--origin", "assetiweave_library"]);
    assert!(library_after
        .as_array()
        .unwrap()
        .iter()
        .any(|record| record["name"] == "lib-skill"));

    // Mount the library skill on a profile: --yes without --unmount must reject.
    let target = seed_mountable_profile(&sandbox, root, "custom-del", "Custom Del");
    let mounted = sandbox.run_json_ok(&["skill", "mount", "lib-skill", "--profile", "custom-del"]);
    assert_eq!(mounted["updated_count"], 1);
    let library_link = target.join("lib-skill");
    assert!(std::fs::symlink_metadata(&library_link)
        .expect("library symlink")
        .file_type()
        .is_symlink());

    let failure = sandbox.run_failure_json(&["skill", "delete", "lib-skill", "--yes"]);
    let message = failure["error"]["message"].as_str().expect("message");
    assert!(
        message.contains("--unmount") || message.contains("enabled mounts"),
        "unexpected delete error message: {message}"
    );
    assert!(std::fs::symlink_metadata(&library_link).is_ok());

    // `--dry-run --unmount` previews the enabled mount.
    let preview_unmount =
        sandbox.run_json_ok(&["skill", "delete", "lib-skill", "--dry-run", "--unmount"]);
    assert_eq!(preview_unmount["deleted"], false);
    let enabled_mounts = preview_unmount["enabled_mounts"].as_array().unwrap();
    assert_eq!(enabled_mounts.len(), 1);
    assert_eq!(enabled_mounts[0]["profile_id"], "custom-del");

    let table =
        sandbox.run_table_stdout(&["skill", "delete", "lib-skill", "--dry-run", "--unmount"]);
    assert!(table.contains("Delete plan (dry-run)"), "table:\n{table}");
    assert!(table.contains("Asset: lib-skill"), "table:\n{table}");
    assert!(!table.contains("\"ok\""));

    // `--yes --unmount` unmounts the symlink and deletes the library skill.
    let deleted = sandbox.run_json_ok(&["skill", "delete", "lib-skill", "--yes", "--unmount"]);
    assert_eq!(deleted["deleted"], true);
    assert!(std::fs::symlink_metadata(&library_link).is_err());
    let library_final = sandbox.run_json_ok(&["skill", "list", "--origin", "assetiweave_library"]);
    assert!(library_final
        .as_array()
        .unwrap()
        .iter()
        .all(|record| record["name"] != "lib-skill"));
}

#[test]
fn skill_mount_partial_item_failure_returns_nonzero_error_state() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let target = seed_mountable_profile(&sandbox, root, "custom-one", "Custom One");
    let occupied = target.join("alpha-skill");
    std::fs::write(&occupied, "occupied by ordinary file").expect("write occupied path");

    let failure = sandbox.run_failure_json(&[
        "skill",
        "mount",
        "alpha-skill",
        "beta-skill",
        "--profile",
        "custom-one",
    ]);
    assert_eq!(failure["error"]["code"], "PARTIAL_FAILURE");
    let details = &failure["error"]["details"];
    assert_eq!(details["requested_count"], 2);
    assert_eq!(details["updated_count"], 1);
    assert_eq!(details["error_count"], 1);
    assert!(details["results"][0]["errors"][0]["asset_id"]
        .as_str()
        .is_some());
    assert!(details["results"][0]["errors"][0]["message"]
        .as_str()
        .expect("error message")
        .contains("not available for mounting"));

    // The occupied plain file is preserved; the non-conflicting member applied.
    assert_eq!(
        std::fs::read_to_string(&occupied).expect("occupied file preserved"),
        "occupied by ordinary file"
    );
    assert_symlink_to(&target.join("beta-skill"), &source.join("beta-skill"));
    let states = asset_mount_states(&sandbox);
    assert!(states
        .iter()
        .all(|(asset_id, _, _)| asset_id != "alpha-skill"));
    assert_eq!(states.len(), 1);
    assert!(states[0].2);
}

#[test]
fn skill_backup_partial_failure_returns_structured_item_errors() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let source = root.join("skills-src");
    write_skill(&source, "alpha-skill", "Alpha");
    write_skill(&source, "beta-skill", "Beta");
    add_source(&sandbox, "Local Source", &source);
    scan_skills(&sandbox);
    let alpha_id = skill_id(&sandbox, "alpha-skill", "Local Source");
    let beta_id = skill_id(&sandbox, "beta-skill", "Local Source");

    // Back up beta first, then tamper with its backup target so the next batch
    // fails only for beta while still reporting alpha's structured success.
    let initial = sandbox.run_json_ok(&["skill", "backup", "beta-skill"]);
    assert_eq!(initial["backed_up_count"], 1);
    let beta_backup_skill_md = collect_files(&sandbox.home.join("skills"))
        .into_iter()
        .filter(|path| path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md"))
        .find(|path| path.to_string_lossy().contains("beta-skill"))
        .expect("beta skill backup file");
    std::fs::write(
        &beta_backup_skill_md,
        "---\nname: beta-skill\ndescription: tampered\n---\n",
    )
    .expect("tamper beta backup copy");

    let failure = sandbox.run_failure_json(&["skill", "backup", "alpha-skill", "beta-skill"]);
    assert_eq!(failure["error"]["code"], "PARTIAL_FAILURE");
    let details = &failure["error"]["details"];
    assert_eq!(details["requested_count"], 2);
    assert_eq!(details["backed_up_count"], 1);
    assert_eq!(details["error_count"], 1);
    let items = details["items"].as_array().expect("backup items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["requested_ref"], "alpha-skill");
    assert_eq!(items[0]["asset_id"], alpha_id);
    let errors = details["errors"].as_array().expect("backup errors");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["requested_ref"], "beta-skill");
    assert_eq!(errors[0]["asset_id"], beta_id);
    assert!(errors[0]["message"]
        .as_str()
        .expect("error message")
        .contains("already exists with different content"));

    assert!(
        collect_files(&sandbox.home.join("skills"))
            .into_iter()
            .any(
                |path| path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
                    && path.to_string_lossy().contains("alpha-skill")
            ),
        "alpha-skill backup must be written despite beta failure"
    );
}

#[test]
fn skill_backup_succeeds_for_app_local_skill_when_library_wins_dedup() {
    let sandbox = Sandbox::new();
    let app_local_dir = sandbox._dir.path().join("codex-local-skills");
    write_skill(&app_local_dir, "local-helper", "AppLocal helper skill");
    let source_id = add_source(&sandbox, "Codex Local", &app_local_dir);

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
            "UPDATE skill_sources SET origin_type = 'app_import', provider_id = 'codex' WHERE id = ?1",
        )
        .bind(&source_id)
        .execute(&pool)
        .await
        .expect("mark source as app_local");
    });
    scan_skills(&sandbox);

    let original_id = skill_id(&sandbox, "local-helper", "Codex Local");
    let backup = sandbox.run_json_ok(&["skill", "backup", &original_id]);
    assert_eq!(backup["requested_count"], 1);
    assert_eq!(backup["backed_up_count"], 1);
    let item = &backup["items"][0];
    assert_eq!(item["requested_ref"], original_id);
    assert_eq!(item["name"], "local-helper");
    assert_eq!(item["backup_state"], "backed_up");
    // Library copy becomes canonical, so the returned asset_id differs from the original AppLocal id.
    assert_ne!(item["asset_id"], original_id);
}

fn run_git_cli(dir: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("GIT_TERMINAL_PROMPT", "0");
    if let Some(cwd) = dir {
        cmd.current_dir(cwd);
    }
    let output = cmd.output().expect("execute git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn skill_doctor_reconcile_rehydrate_and_enriched_list_contracts_work_end_to_end() {
    let sandbox = Sandbox::new();
    let work = sandbox._dir.path();
    let bare = work.join("remote.git");
    let seed = work.join("seed-repo");
    let checkout = work.join("git-skills-checkout");
    std::fs::create_dir_all(&bare).unwrap();
    run_git_cli(Some(&bare), &["init", "--bare"]);
    run_git_cli(
        None,
        &[
            "clone",
            &bare.to_string_lossy(),
            &seed.to_string_lossy(),
        ],
    );
    run_git_cli(Some(&seed), &["checkout", "-b", "main"]);
    let skill_dir = seed.join("cli-rehydrate-skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: CLI Rehydrate Skill\ndescription: end-to-end test\ndisable-model-invocation: true\n---\n",
    )
    .unwrap();
    run_git_cli(Some(&seed), &["add", "."]);
    run_git_cli(Some(&seed), &["commit", "-m", "v1"]);
    run_git_cli(Some(&seed), &["push", "-u", "origin", "main"]);
    let sha1 = run_git_cli(Some(&seed), &["rev-parse", "HEAD"]);

    run_git_cli(
        None,
        &[
            "clone",
            "--branch",
            "main",
            &bare.to_string_lossy(),
            &checkout.to_string_lossy(),
        ],
    );

    let source_id = add_source(&sandbox, "Git Rehydrate Src", &checkout);
    scan_skills(&sandbox);

    // 1. Enriched `skill list` exposes `slug` and `invocation_mode`
    let list = sandbox.run_json_ok(&["skill", "list", "--source", &source_id]);
    let rows = list.as_array().expect("skill list array");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["slug"], "cli-rehydrate-skill");
    assert_eq!(rows[0]["invocation_mode"], "manual_only");
    let skill_id_val = rows[0]["id"].as_str().expect("skill id").to_string();

    // 2. Enriched `profile list` exposes `scope` and `deployment_strategy`
    let profiles = sandbox.run_json_ok(&["profile", "list"]);
    let profile_rows = profiles.as_array().expect("profile list array");
    let ag_profile = profile_rows
        .iter()
        .find(|p| p["id"] == "antigravity")
        .expect("antigravity profile");
    assert_eq!(ag_profile["scope"], "global");
    assert_eq!(ag_profile["deployment_strategy"], "manifest_reference");

    // Mount onto codex and inspect enriched `skill mounts` (includes optional drift_reason when drifted)
    let _mounted = sandbox.run_json_ok(&["skill", "mount", &skill_id_val, "--profile", "codex"]);
    let ag_mount =
        sandbox.run_json_ok(&["skill", "mount", &skill_id_val, "--profile", "antigravity"]);
    assert_eq!(ag_mount["updated_count"], 1);

    // Simulate Antigravity manifest inherits removal & verify drift_reason on mounts
    let ag_manifest = sandbox.home.join(".gemini/config/skills.json");
    std::fs::write(&ag_manifest, r#"{"entries": [], "inherits": []}"#).unwrap();
    let mounts_before_delete = sandbox.run_json_ok(&["skill", "mounts", "--profile", "antigravity"]);
    let ag_row_before = mounts_before_delete
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["asset_id"] == skill_id_val)
        .expect("ag mount row");
    assert_eq!(ag_row_before["drift_reason"], "missing_inherits");

    // Also add an unmanaged app_import source
    let app_import_dir = work.join("unmanaged-app-skills");
    write_skill(&app_import_dir, "loose-app-skill", "Unmanaged app import");
    let app_src_id = add_source(&sandbox, "Loose App", &app_import_dir);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query("UPDATE skill_sources SET origin_type = 'app_import', provider_id = 'codex' WHERE id = ?1")
            .bind(&app_src_id)
            .execute(&pool)
            .await
            .unwrap();
    });
    scan_skills(&sandbox);

    // Delete local git checkout so `missing_local` triggers after scan
    std::fs::remove_dir_all(&checkout).unwrap();
    scan_skills(&sandbox);

    // Record `skills` revision before read-only `doctor` and `--dry-run` reconcile
    let rev_before = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM state_revisions WHERE domain = 'skills'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    });

    // 3. `aiwc skill doctor --format json` detects issues with zero DB writes
    let doctor = sandbox.run_json_ok(&["skill", "doctor"]);
    assert_eq!(doctor["healthy"], false);
    let cats: Vec<&str> = doctor["issues"]
        .as_array()
        .expect("issues")
        .iter()
        .filter_map(|item| item["category"].as_str())
        .collect();
    assert!(cats.contains(&"missing_inherits"), "{cats:?}");
    assert!(cats.contains(&"missing_local_git_source"), "{cats:?}");
    assert!(cats.contains(&"unmanaged_app_import"), "{cats:?}");

    // `aiwc skill mounts --format json` exposes drift_reason when source path is missing
    let mounts = sandbox.run_json_ok(&["skill", "mounts", "--profile", "antigravity"]);
    let ag_row = mounts
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["asset_id"] == skill_id_val)
        .expect("ag mount row");
    assert_eq!(ag_row["drift_reason"], "source_path_missing");

    // 4. `aiwc skill reconcile --dry-run --format json` performs zero DB or disk writes
    let reconcile_dry =
        sandbox.run_json_ok(&["skill", "reconcile", "--target", "antigravity", "--dry-run"]);
    assert_eq!(reconcile_dry["dry_run"], true);
    assert_eq!(reconcile_dry["changed_count"], 1);
    assert_eq!(
        std::fs::read_to_string(&ag_manifest).unwrap(),
        r#"{"entries": [], "inherits": []}"#
    );

    let rev_after_readonly = runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM state_revisions WHERE domain = 'skills'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert_eq!(
        rev_before, rev_after_readonly,
        "doctor and --dry-run reconcile must perform zero DB writes"
    );

    // 5. Real `aiwc skill reconcile` restores Antigravity inherits
    let reconcile_live = sandbox.run_json_ok(&["skill", "reconcile", "--target", "antigravity"]);
    assert_eq!(reconcile_live["dry_run"], false);
    assert_eq!(reconcile_live["changed_count"], 1);

    // Push v2 commit so `--lock-sha` proves pinned SHA checkout
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: CLI Rehydrate Skill\ndescription: v2\ndisable-model-invocation: true\n---\n",
    )
    .unwrap();
    run_git_cli(Some(&seed), &["add", "."]);
    run_git_cli(Some(&seed), &["commit", "-m", "v2"]);
    run_git_cli(Some(&seed), &["push", "origin", "main"]);

    // 6. `aiwc skill rehydrate --dry-run` previews without cloning
    let rehydrate_dry = sandbox.run_json_ok(&["skill", "rehydrate", "--dry-run"]);
    assert_eq!(rehydrate_dry["dryRun"], true);
    assert!(!checkout.exists());

    // 7. `aiwc skill rehydrate --source ... --lock-sha` clones sha1 and reconciles targets
    let rehydrate_live =
        sandbox.run_json_ok(&["skill", "rehydrate", "--source", &source_id, "--lock-sha"]);
    assert_eq!(rehydrate_live["dryRun"], false);
    assert_eq!(rehydrate_live["sources"][0]["action"], "cloned");
    assert_eq!(rehydrate_live["sources"][0]["checkedOutSha"], sha1);
    assert_eq!(run_git_cli(Some(&checkout), &["rev-parse", "HEAD"]), sha1);

    // 8. `aiwc skill --help-all --format json` exposes reconcile/doctor/rehydrate metadata
    let help_all = sandbox.run_json_ok(&["skill", "--help-all"]);
    let subcommands = help_all["command"]["subcommands"]
        .as_array()
        .expect("skill subcommands");
    let find_sub = |name: &str| {
        subcommands
            .iter()
            .find(|cmd| cmd["name"] == name)
            .unwrap_or_else(|| panic!("missing `{name}` in skill --help-all"))
    };
    assert_eq!(find_sub("doctor")["derived"]["mutates_state"], false);
    assert_eq!(find_sub("reconcile")["derived"]["mutates_state"], true);
    assert_eq!(find_sub("reconcile")["derived"]["supports_dry_run"], true);
    assert_eq!(find_sub("rehydrate")["derived"]["mutates_state"], true);
    assert_eq!(find_sub("rehydrate")["derived"]["supports_dry_run"], true);
}
