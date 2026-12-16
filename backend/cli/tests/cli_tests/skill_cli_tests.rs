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
            "INSERT INTO asset_groups (id, name, description, color, asset_kind, display_icon, icon_svg, enabled, sort_order, rules_payload, created_at, updated_at) \
             VALUES (?1, ?2, NULL, '#10b981', 'skill', NULL, NULL, 1, 0, ?3, ?4, ?4)",
        )
        .bind(group_id)
        .bind(name)
        .bind(r#"{"source_ids":[],"relative_path_globs":[],"name_contains":null}"#)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset group");
        sqlx::query(
            "INSERT INTO asset_group_members (group_id, asset_id, created_at) VALUES (?1, ?2, ?3)",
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
        sqlx::query("UPDATE asset_groups SET name = ?1 WHERE id = ?2")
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
        "include": {"kinds": [], "tags": [], "groups": [], "sources": [], "path_patterns": []},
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
        sqlx::query("INSERT INTO profiles (id, payload) VALUES (?1, ?2)")
            .bind(id)
            .bind(payload)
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
            "INSERT INTO asset_mounts (asset_id, profile_id, enabled, strategy, created_at, updated_at) \
             VALUES (?1, ?2, 1, 'symlink_to_source', ?3, ?3)",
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

    // 首次调用触发 bootstrap 并种入默认持久化 Profile。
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
        "render",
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
    assert_eq!(dormant["deployment_strategy"], "render");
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
