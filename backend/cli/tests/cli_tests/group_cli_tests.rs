//! #468 `aiwc skill group` 全生命周期、成员编排与 `--members-stdin` 端到端契约。
//!
//! 全部通过隔离临时 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH` 驱动真实
//! `aiwc` 二进制，覆盖 create / list / show / update / delete 与 member list /
//! add / remove / set / --clear，以及组内同名冲突与状态持久化。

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

    fn run_raw(&self, args: &[&str], stdin: Option<&str>) -> Output {
        let mut command = self.command(args);
        if let Some(text) = stdin {
            command.write_stdin(text.as_bytes().to_vec());
        }
        command.output().expect("run aiwc")
    }

    fn run_json_raw(&self, args: &[&str], stdin: Option<&str>) -> Output {
        let mut full_args: Vec<&str> = args.to_vec();
        if !full_args.contains(&"--format") {
            full_args.extend_from_slice(&["--format", "json"]);
        }
        self.run_raw(&full_args, stdin)
    }

    fn run_json_ok(&self, args: &[&str]) -> Value {
        self.run_json_ok_stdin(args, None)
    }

    fn run_json_ok_stdin(&self, args: &[&str], stdin: Option<&str>) -> Value {
        let output = self.run_json_raw(args, stdin);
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
        self.run_failure_json_stdin(args, None)
    }

    fn run_failure_json_stdin(&self, args: &[&str], stdin: Option<&str>) -> Value {
        let output = self.run_json_raw(args, stdin);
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
        let output = self.run_raw(args, None);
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

/// 两个来源：Alpha Source 含 alpha-skill + shared-name；Beta Source 含 beta-skill + shared-name。
struct Seeded {
    sandbox: Sandbox,
    alpha_source_id: String,
    alpha_id: String,
    beta_id: String,
    shared_alpha_id: String,
    shared_beta_id: String,
}

fn seed_two_sources() -> Seeded {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let alpha_root = root.join("alpha-source");
    let beta_root = root.join("beta-source");
    write_skill(&alpha_root, "alpha-skill", "Alpha writing helper");
    write_skill(&alpha_root, "shared-name", "Shared alpha copy");
    write_skill(&beta_root, "beta-skill", "Beta research helper");
    write_skill(&beta_root, "shared-name", "Shared beta copy");
    let alpha_source_id = add_source(&sandbox, "Alpha Source", &alpha_root);
    let beta_source_id = add_source(&sandbox, "Beta Source", &beta_root);
    scan_skills(&sandbox);
    let skills = sandbox.run_json_ok(&["skill", "list"]);
    let id_for = |name: &str, source: &str| -> String {
        skills
            .as_array()
            .expect("skill list array")
            .iter()
            .find(|row| row["name"] == name && row["source_name"] == source)
            .unwrap_or_else(|| panic!("missing skill {name} from {source}: {skills}"))["id"]
            .as_str()
            .expect("asset id")
            .to_string()
    };
    let alpha_id = id_for("alpha-skill", "Alpha Source");
    let beta_id = id_for("beta-skill", "Beta Source");
    let shared_alpha_id = id_for("shared-name", "Alpha Source");
    let shared_beta_id = id_for("shared-name", "Beta Source");
    let _ = beta_source_id;
    Seeded {
        sandbox,
        alpha_source_id,
        alpha_id,
        beta_id,
        shared_alpha_id,
        shared_beta_id,
    }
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

fn seed_mount(sandbox: &Sandbox, asset_id: &str, profile_id: &str, enabled: bool) {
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
             VALUES (?1, ?2, ?3, ?4, ?4)",
        )
        .bind(asset_id)
        .bind(profile_id)
        .bind(if enabled { 1 } else { 0 })
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .expect("insert asset mount");
    });
}

fn json_array<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key]
        .as_array()
        .unwrap_or_else(|| panic!("expected array at `{key}`: {value}"))
}

fn sorted_strings(value: &Value) -> Vec<String> {
    let mut items = value
        .as_array()
        .unwrap_or_else(|| panic!("expected string array: {value}"))
        .iter()
        .map(|item| item.as_str().expect("string item").to_string())
        .collect::<Vec<_>>();
    items.sort();
    items
}

fn ids_in(array: &[Value], key: &str) -> Vec<String> {
    let mut ids = array
        .iter()
        .map(|item| {
            item[key]
                .as_str()
                .unwrap_or_else(|| panic!("missing `{key}` in {item}"))
                .to_string()
        })
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

fn sorted_names(items: &[Value]) -> Vec<String> {
    let mut names = items
        .iter()
        .map(|item| item["name"].as_str().expect("name").to_string())
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn member_by_asset<'a>(detail: &'a Value, asset_id: &str) -> &'a Value {
    json_array(detail, "members")
        .iter()
        .find(|member| member["asset_id"] == asset_id)
        .unwrap_or_else(|| panic!("missing member {asset_id} in {detail}"))
}

fn sorted_pair(a: &str, b: &str) -> Vec<String> {
    let mut ids = vec![a.to_string(), b.to_string()];
    ids.sort();
    ids
}

#[test]
fn group_create_with_rules_members_stdin_and_name_conflicts_then_list_show() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;

    // create：动态规则（来源 + 名称关键字）+ --member + --members-stdin（换行文本，含重复与空白）。
    let stdin_lines =
        "  beta-skill \nAlpha Source:shared-name\nBeta Source:shared-name\nbeta-skill\n\n";
    let created = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "create",
            "--name",
            "Writing Kit",
            "--description",
            "Writing helpers",
            "--color",
            "#123456",
            "--disabled",
            "--source",
            "Alpha Source",
            "--name-contains",
            "alpha",
            "--member",
            "alpha-skill",
            "--members-stdin",
        ],
        Some(stdin_lines),
    );
    assert_eq!(created["operation"], "create");
    let conflicts = json_array(&created, "name_conflicts");
    assert_eq!(
        conflicts.len(),
        1,
        "expected shared-name conflict: {created}"
    );
    assert_eq!(conflicts[0]["link_name"], "shared-name");
    assert_eq!(
        ids_in(json_array(&conflicts[0], "members"), "asset_id"),
        sorted_pair(&seeded.shared_alpha_id, &seeded.shared_beta_id)
    );
    let mut conflict_sources = json_array(&conflicts[0], "members")
        .iter()
        .map(|member| {
            member["source_name"]
                .as_str()
                .expect("source_name")
                .to_string()
        })
        .collect::<Vec<_>>();
    conflict_sources.sort();
    assert_eq!(conflict_sources, vec!["Alpha Source", "Beta Source"]);

    let group_id = created["group"]["id"]
        .as_str()
        .expect("created group id")
        .to_string();
    assert!(!group_id.is_empty());
    let group = &created["group"];
    assert_eq!(group["name"], "Writing Kit");
    assert_eq!(group["description"], "Writing helpers");
    assert_eq!(group["color"], "#123456");
    assert_eq!(group["enabled"], false);
    assert_eq!(
        group["rules"]["source_ids"],
        json!([seeded.alpha_source_id])
    );
    assert_eq!(group["rules"]["relative_path_globs"], json!([]));
    assert_eq!(group["rules"]["name_contains"], "alpha");
    assert_eq!(group["member_count"], 4);
    assert_eq!(group["manual_member_count"], 4);
    assert_eq!(group["rule_member_count"], 0);
    let mut all_manual = vec![
        seeded.alpha_id.clone(),
        seeded.beta_id.clone(),
        seeded.shared_alpha_id.clone(),
        seeded.shared_beta_id.clone(),
    ];
    all_manual.sort();
    assert_eq!(sorted_strings(&group["manual_asset_ids"]), all_manual);
    // 成员去重：仅 4 条（beta 重复输入被去重），alpha 同时命中手动与规则。
    assert_eq!(json_array(group, "members").len(), 4);
    let alpha_member = member_by_asset(group, &seeded.alpha_id);
    assert_eq!(alpha_member["name"], "alpha-skill");
    assert_eq!(alpha_member["origin"], "manual_and_rule");
    assert_eq!(alpha_member["source_id"], seeded.alpha_source_id);
    assert_eq!(alpha_member["source_name"], "Alpha Source");
    assert_eq!(alpha_member["description"], "Alpha writing helper");
    assert!(alpha_member["display_path"]
        .as_str()
        .expect("display_path")
        .contains("alpha-skill"));
    assert_eq!(member_by_asset(group, &seeded.beta_id)["origin"], "manual");
    assert_eq!(
        member_by_asset(group, &seeded.shared_beta_id)["source_name"],
        "Beta Source"
    );

    // group list：字段稳定，无 --profile 时 mount_coverage 为 null。
    let listed = sandbox.run_json_ok(&["skill", "group", "list"]);
    let rows = listed.as_array().expect("group list data array");
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["id"], group_id);
    assert_eq!(row["name"], "Writing Kit");
    assert_eq!(row["description"], "Writing helpers");
    assert_eq!(row["color"], "#123456");
    assert_eq!(row["enabled"], false);
    assert_eq!(row["member_count"], 4);
    assert_eq!(row["manual_member_count"], 4);
    assert_eq!(row["rule_member_count"], 0);
    assert!(row["mount_coverage"].is_null(), "coverage: {row}");

    // 预置自定义 Profile 与挂载（含一个 disabled 挂载，不应计入覆盖率）。
    seed_custom_profile(sandbox, "custom-team", "Team Custom", "~/team-skills");
    seed_mount(sandbox, &seeded.alpha_id, "custom-team", true);
    seed_mount(sandbox, &seeded.beta_id, "custom-team", true);
    seed_mount(sandbox, &seeded.shared_alpha_id, "custom-team", false);

    for profile_ref in ["custom-team", "Team Custom"] {
        let covered = sandbox.run_json_ok(&["skill", "group", "list", "--profile", profile_ref]);
        let row = &covered.as_array().expect("array")[0];
        let coverage = &row["mount_coverage"];
        assert_eq!(coverage["profile_id"], "custom-team");
        assert_eq!(coverage["profile_name"], "Team Custom");
        assert_eq!(coverage["member_count"], 4);
        assert_eq!(coverage["mounted_count"], 2);
        assert_eq!(coverage["unmounted_count"], 2);
        assert_eq!(
            sorted_strings(&coverage["mounted_asset_ids"]),
            sorted_pair(&seeded.alpha_id, &seeded.beta_id)
        );
        assert_eq!(
            sorted_strings(&coverage["unmounted_asset_ids"]),
            sorted_pair(&seeded.shared_alpha_id, &seeded.shared_beta_id)
        );
    }

    let unknown_profile =
        sandbox.run_failure_json(&["skill", "group", "list", "--profile", "missing-profile"]);
    assert_eq!(unknown_profile["error"]["code"], "PROFILE_NOT_FOUND");

    // group show：小写名称解析；规则 / 成员 / 来源 / 同名冲突齐全。
    let shown = sandbox.run_json_ok(&["skill", "group", "show", "writing kit"]);
    assert_eq!(shown["id"], group_id);
    assert_eq!(shown["name"], "Writing Kit");
    assert_eq!(
        shown["rules"]["source_ids"],
        json!([seeded.alpha_source_id])
    );
    assert_eq!(shown["rules"]["name_contains"], "alpha");
    assert_eq!(json_array(&shown, "members").len(), 4);
    assert_eq!(
        member_by_asset(&shown, &seeded.alpha_id)["origin"],
        "manual_and_rule"
    );
    assert_eq!(
        member_by_asset(&shown, &seeded.shared_alpha_id)["source_name"],
        "Alpha Source"
    );
    assert_eq!(json_array(&shown, "name_conflicts").len(), 1);
    assert_eq!(shown["name_conflicts"][0]["link_name"], "shared-name");
    assert_eq!(
        ids_in(
            json_array(&shown["name_conflicts"][0], "members"),
            "asset_id"
        ),
        sorted_pair(&seeded.shared_alpha_id, &seeded.shared_beta_id)
    );

    // member list 与 show 使用同一详情投影。
    let member_list = sandbox.run_json_ok(&["skill", "group", "member", "list", &group_id]);
    assert_eq!(member_list, shown);

    // 表格模式：不输出裸 JSON，输出可读摘要。
    let list_table = sandbox.run_table_stdout(&["skill", "group", "list"]);
    for header in [
        "Name",
        "ID",
        "Enabled",
        "Manual",
        "Rule",
        "Members",
        "Description",
    ] {
        assert!(
            list_table.contains(header),
            "missing list header {header} in:\n{list_table}"
        );
    }
    assert!(list_table.contains("Writing Kit"));
    assert!(list_table.contains("disabled"));
    assert!(list_table.contains("Total: 1 skill groups"));
    assert!(!list_table.contains("\"ok\""));

    let covered_table =
        sandbox.run_table_stdout(&["skill", "group", "list", "--profile", "Team Custom"]);
    assert!(covered_table.contains("Coverage"), "{covered_table}");
    assert!(covered_table.contains("2/4"), "{covered_table}");

    let show_table = sandbox.run_table_stdout(&["skill", "group", "show", &group_id]);
    for needle in [
        "Writing Kit",
        "Rules",
        "Members",
        "manual_and_rule",
        "Alpha Source",
        "Name conflicts",
        "shared-name",
        &seeded.shared_alpha_id,
        &seeded.shared_beta_id,
    ] {
        assert!(
            show_table.contains(needle),
            "missing '{needle}' in show table:\n{show_table}"
        );
    }
    assert!(!show_table.contains("\"ok\""));

    // 空列表表格输出。
    sandbox.run_json_ok(&["skill", "group", "delete", &group_id, "--yes"]);
    let empty_table = sandbox.run_table_stdout(&["skill", "group", "list"]);
    assert!(empty_table.contains("No skill groups found."));
    let empty_show = sandbox.run_failure_json(&["skill", "group", "show", &group_id]);
    assert_eq!(empty_show["error"]["code"], "GROUP_NOT_FOUND");
}

#[test]
fn group_create_validation_empty_stdin_and_truncated_stdin() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;

    // 无任何成员参数：允许创建空分组。
    let empty = sandbox.run_json_ok(&["skill", "group", "create", "--name", "Empty Group"]);
    assert_eq!(empty["group"]["name"], "Empty Group");
    assert_eq!(empty["group"]["member_count"], 0);
    assert_eq!(empty["group"]["manual_asset_ids"], json!([]));
    assert_eq!(empty["name_conflicts"], json!([]));
    assert_eq!(empty["group"]["enabled"], true);

    // 显式 --members-stdin 但解析为空集：校验失败。
    let empty_stdin = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "create",
            "--name",
            "Bad Group",
            "--members-stdin",
        ],
        Some("  \n\n"),
    );
    assert_eq!(empty_stdin["error"]["code"], "INVALID_PARAMETER");

    // JSON 数组形式 + 去重保序。
    let created = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "create",
            "--name",
            "Json Group",
            "--members-stdin",
        ],
        Some(r#"["beta-skill", "alpha-skill", " beta-skill ", ""]"#),
    );
    assert_eq!(
        sorted_names(json_array(&created["group"], "members")),
        vec!["alpha-skill".to_string(), "beta-skill".to_string()]
    );
    assert_eq!(json_array(&created["group"], "members").len(), 2);

    // JSON 非法或非字符串数组：校验失败。
    let bad_json = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "create",
            "--name",
            "Bad Json",
            "--members-stdin",
        ],
        Some(r#"["alpha-skill", 1]"#),
    );
    assert_eq!(bad_json["error"]["code"], "INVALID_PARAMETER");
    assert!(bad_json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--members-stdin"));

    // 空名称。
    let blank_name = sandbox.run_failure_json(&["skill", "group", "create", "--name", "   "]);
    assert_eq!(blank_name["error"]["code"], "INVALID_PARAMETER");

    // 未知来源引用与未知 Skill 引用。
    let unknown_source = sandbox.run_failure_json(&[
        "skill",
        "group",
        "create",
        "--name",
        "Bad Source",
        "--source",
        "No Such Source",
    ]);
    assert_eq!(unknown_source["error"]["code"], "SOURCE_NOT_FOUND");
    let unknown_skill = sandbox.run_failure_json(&[
        "skill",
        "group",
        "create",
        "--name",
        "Bad Member",
        "--member",
        "no-such-skill",
    ]);
    assert_eq!(unknown_skill["error"]["code"], "SKILL_NOT_FOUND");

    // 裸名称歧义：命中两个 shared-name 候选。
    let ambiguous = sandbox.run_failure_json(&[
        "skill",
        "group",
        "member",
        "add",
        "Empty Group",
        "shared-name",
    ]);
    assert_eq!(ambiguous["error"]["code"], "AMBIGUOUS_SKILL_REF");
    assert_eq!(
        json_array(&ambiguous["error"]["details"], "candidates").len(),
        2
    );

    // 分组名称歧义（不区分大小写）与未知分组。
    let duplicate = sandbox.run_json_ok(&["skill", "group", "create", "--name", "empty group"]);
    assert_eq!(duplicate["group"]["name"], "empty group");
    let ambiguous_group = sandbox.run_failure_json(&["skill", "group", "show", "EMPTY GROUP"]);
    assert_eq!(ambiguous_group["error"]["code"], "AMBIGUOUS_GROUP_REF");
    let unknown_group = sandbox.run_failure_json(&["skill", "group", "show", "no-such-group"]);
    assert_eq!(unknown_group["error"]["code"], "GROUP_NOT_FOUND");
}

#[test]
fn group_update_partial_keeps_unspecified_fields_and_replaces_rules() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;

    let created = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "create",
            "--name",
            "Original",
            "--description",
            "Keep me",
            "--color",
            "#abcdef",
            "--name-contains",
            "alpha",
            "--member",
            "alpha-skill",
            "--member",
            "Alpha Source:shared-name",
            "--member",
            "Beta Source:shared-name",
            "--members-stdin",
        ],
        Some(r#"["beta-skill"]"#),
    );
    let group_id = created["group"]["id"].as_str().unwrap().to_string();
    assert_eq!(json_array(&created, "name_conflicts").len(), 1);

    // 只改名称与启用状态：其余字段（描述/颜色/规则/成员/冲突）保留。
    let updated = sandbox.run_json_ok(&[
        "skill",
        "group",
        "update",
        "original",
        "--name",
        "Renamed",
        "--enabled",
    ]);
    assert_eq!(updated["operation"], "update");
    let group = &updated["group"];
    assert_eq!(group["id"], group_id);
    assert_eq!(group["name"], "Renamed");
    assert_eq!(group["description"], "Keep me");
    assert_eq!(group["color"], "#abcdef");
    assert_eq!(group["enabled"], true);
    assert_eq!(group["rules"]["name_contains"], "alpha");
    assert_eq!(group["member_count"], 4);
    assert_eq!(json_array(&updated, "name_conflicts").len(), 1);

    // 只改规则来源与 glob：仅替换显式指定的子字段，未指定的名称关键字保留。
    let rules_only = sandbox.run_json_ok(&[
        "skill",
        "group",
        "update",
        &group_id,
        "--source",
        "Alpha Source",
        "--glob",
        "beta-*",
    ]);
    let group = &rules_only["group"];
    assert_eq!(group["name"], "Renamed");
    assert_eq!(group["description"], "Keep me");
    assert_eq!(group["color"], "#abcdef");
    assert_eq!(group["enabled"], true);
    assert_eq!(
        group["rules"]["source_ids"],
        json!([seeded.alpha_source_id])
    );
    assert_eq!(group["rules"]["relative_path_globs"], json!(["beta-*"]));
    assert_eq!(group["rules"]["name_contains"], "alpha");
    // 手动成员仍保留 4 个（beta 手动成员与规则无冲突）。
    assert_eq!(group["manual_member_count"], 4);

    // 只改名称关键字：来源与 globs 保持。
    let name_only = sandbox.run_json_ok(&[
        "skill",
        "group",
        "update",
        &group_id,
        "--name-contains",
        "beta",
    ]);
    let group = &name_only["group"];
    assert_eq!(
        group["rules"]["source_ids"],
        json!([seeded.alpha_source_id])
    );
    assert_eq!(group["rules"]["relative_path_globs"], json!(["beta-*"]));
    assert_eq!(group["rules"]["name_contains"], "beta");

    // 只改 glob：来源与名称关键字保持。
    let glob_only =
        sandbox.run_json_ok(&["skill", "group", "update", &group_id, "--glob", "gamma-*"]);
    let group = &glob_only["group"];
    assert_eq!(
        group["rules"]["source_ids"],
        json!([seeded.alpha_source_id])
    );
    assert_eq!(group["rules"]["relative_path_globs"], json!(["gamma-*"]));
    assert_eq!(group["rules"]["name_contains"], "beta");

    // 只改描述：规则与名称保持。
    let desc_only = sandbox.run_json_ok(&[
        "skill",
        "group",
        "update",
        "Renamed",
        "--description",
        "Updated description",
    ]);
    assert_eq!(desc_only["group"]["name"], "Renamed");
    assert_eq!(desc_only["group"]["description"], "Updated description");
    assert_eq!(
        desc_only["group"]["rules"]["relative_path_globs"],
        json!(["gamma-*"])
    );

    // --clear-rules 清空全部动态规则，其他字段保持。
    let cleared = sandbox.run_json_ok(&[
        "skill",
        "group",
        "update",
        &group_id,
        "--disabled",
        "--clear-rules",
    ]);
    assert_eq!(cleared["group"]["enabled"], false);
    assert_eq!(cleared["group"]["rules"]["source_ids"], json!([]));
    assert_eq!(cleared["group"]["rules"]["relative_path_globs"], json!([]));
    assert_eq!(cleared["group"]["rules"]["name_contains"], Value::Null);
    assert_eq!(cleared["group"]["manual_member_count"], 4);

    // --clear-rules 与规则选项互斥。
    let conflict = sandbox.run_failure_json(&[
        "skill",
        "group",
        "update",
        &group_id,
        "--clear-rules",
        "--source",
        "Alpha Source",
    ]);
    assert_eq!(conflict["error"]["code"], "INVALID_PARAMETER");

    // 空名称 / 未知分组。
    let blank = sandbox.run_failure_json(&["skill", "group", "update", &group_id, "--name", " "]);
    assert_eq!(blank["error"]["code"], "INVALID_PARAMETER");
    let missing = sandbox.run_failure_json(&["skill", "group", "update", "nope", "--name", "X"]);
    assert_eq!(missing["error"]["code"], "GROUP_NOT_FOUND");

    // 表格模式摘要。
    let table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "update",
        "Renamed",
        "--description",
        "Table desc",
    ]);
    assert!(table.contains("Updated skill group"), "{table}");
    assert!(table.contains("Renamed"), "{table}");
    assert!(table.contains("Table desc"), "{table}");
    assert!(!table.contains("\"ok\""));
}

#[test]
fn group_delete_preview_gate_and_confirm() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;
    let created = sandbox.run_json_ok(&[
        "skill",
        "group",
        "create",
        "--name",
        "Doomed",
        "--member",
        "alpha-skill",
    ]);
    let group_id = created["group"]["id"].as_str().unwrap().to_string();

    // 裸调用（无 --yes 无 --dry-run）：校验失败非零退出，零副作用。
    let bare = sandbox.run_failure_json(&["skill", "group", "delete", "doomed"]);
    assert_eq!(bare["error"]["code"], "INVALID_PARAMETER");
    let bare_message = bare["error"]["message"]
        .as_str()
        .expect("error message string");
    assert!(bare_message.contains("--yes"), "{bare}");
    let after_bare = sandbox.run_json_ok(&["skill", "group", "list"]);
    assert_eq!(after_bare.as_array().unwrap().len(), 1);

    // --dry-run（无需 --yes）：只读预览成功，零副作用。
    let preview = sandbox.run_json_ok(&["skill", "group", "delete", "doomed", "--dry-run"]);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["deleted"], false);
    assert_eq!(preview["group"]["id"], group_id);
    assert_eq!(preview["group"]["name"], "Doomed");
    assert_eq!(preview["group"]["members"].as_array().unwrap().len(), 1);
    let after_preview = sandbox.run_json_ok(&["skill", "group", "list"]);
    assert_eq!(after_preview.as_array().unwrap().len(), 1);

    // --dry-run（即使同时带 --yes）仍仅预览。
    let dry_run =
        sandbox.run_json_ok(&["skill", "group", "delete", &group_id, "--dry-run", "--yes"]);
    assert_eq!(dry_run["dry_run"], true);
    assert_eq!(dry_run["deleted"], false);
    let after_dry = sandbox.run_json_ok(&["skill", "group", "list"]);
    assert_eq!(after_dry.as_array().unwrap().len(), 1);

    // 表格预览。
    let preview_table =
        sandbox.run_table_stdout(&["skill", "group", "delete", &group_id, "--dry-run"]);
    assert!(
        preview_table.contains("Deletion preview"),
        "{preview_table}"
    );
    assert!(preview_table.contains("Doomed"), "{preview_table}");
    assert!(preview_table.contains("--yes"), "{preview_table}");
    assert!(!preview_table.contains("\"ok\""));

    // 未知分组删除失败（即使带 --yes）。
    let unknown = sandbox.run_failure_json(&["skill", "group", "delete", "missing", "--yes"]);
    assert_eq!(unknown["error"]["code"], "GROUP_NOT_FOUND");

    // 显式 --yes 才真正持久删除。
    let deleted = sandbox.run_json_ok(&["skill", "group", "delete", "Doomed", "--yes"]);
    assert_eq!(deleted["dry_run"], false);
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["group"]["id"], group_id);
    let after_delete = sandbox.run_json_ok(&["skill", "group", "list"]);
    assert!(after_delete.as_array().unwrap().is_empty());
    let show_after = sandbox.run_failure_json(&["skill", "group", "show", &group_id]);
    assert_eq!(show_after["error"]["code"], "GROUP_NOT_FOUND");

    // 表格删除确认。
    let second = sandbox.run_json_ok(&["skill", "group", "create", "--name", "Doomed 2"]);
    let second_id = second["group"]["id"].as_str().unwrap().to_string();
    let delete_table = sandbox.run_table_stdout(&["skill", "group", "delete", &second_id, "--yes"]);
    assert!(
        delete_table.contains("Deleted skill group"),
        "{delete_table}"
    );
    assert!(delete_table.contains("Doomed 2"), "{delete_table}");
    assert!(!delete_table.contains("\"ok\""));
}

#[test]
fn group_member_add_remove_set_and_clear_with_name_conflicts() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;
    let created = sandbox.run_json_ok(&["skill", "group", "create", "--name", "Member Lab"]);
    let group_id = created["group"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["group"]["member_count"], 0);

    // add：位置参数 + --members-stdin（JSON 数组）合并去重保序；回执含冲突明细。
    let added = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "member",
            "add",
            "Member Lab",
            "alpha-skill",
            "--members-stdin",
        ],
        Some(r#"["beta-skill", "Alpha Source:shared-name", "Beta Source:shared-name", "beta-skill", "alpha-skill"]"#),
    );
    assert_eq!(added["group_id"], group_id);
    assert_eq!(
        sorted_names(json_array(&added, "added")),
        vec!["alpha-skill", "beta-skill", "shared-name", "shared-name"]
    );
    assert_eq!(
        ids_in(json_array(&added, "added"), "asset_id"),
        vec![
            seeded.alpha_id.clone(),
            seeded.beta_id.clone(),
            seeded.shared_alpha_id.clone(),
            seeded.shared_beta_id.clone(),
        ]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
    assert!(json_array(&added, "already_present").is_empty());
    assert_eq!(json_array(&added, "name_conflicts").len(), 1);

    // add 幂等：再次 add 已存在成员进入 already_present，不重复写入。
    let again = sandbox.run_json_ok(&[
        "skill",
        "group",
        "member",
        "add",
        &group_id,
        "alpha-skill",
        "Beta Source:shared-name",
    ]);
    assert!(json_array(&again, "added").is_empty());
    assert_eq!(
        ids_in(json_array(&again, "already_present"), "asset_id"),
        sorted_pair(&seeded.alpha_id, &seeded.shared_beta_id)
    );
    assert_eq!(json_array(&again, "name_conflicts").len(), 1);

    // remove：移出手动成员，未手动存在的进入 not_present。
    let removed = sandbox.run_json_ok(&[
        "skill",
        "group",
        "member",
        "remove",
        "Member Lab",
        "beta-skill",
        "alpha-skill",
    ]);
    assert_eq!(removed["group_id"], group_id);
    assert_eq!(
        ids_in(json_array(&removed, "removed"), "asset_id"),
        sorted_pair(&seeded.alpha_id, &seeded.beta_id)
    );
    assert!(json_array(&removed, "not_present").is_empty());
    // 两个同名 shared-name 仍在组内，冲突保留。
    assert_eq!(json_array(&removed, "name_conflicts").len(), 1);

    let removed_absent = sandbox.run_json_ok(&[
        "skill",
        "group",
        "member",
        "remove",
        &group_id,
        "beta-skill",
    ]);
    assert!(json_array(&removed_absent, "removed").is_empty());
    assert_eq!(
        ids_in(json_array(&removed_absent, "not_present"), "asset_id"),
        vec![seeded.beta_id.clone()]
    );

    let after_remove = sandbox.run_json_ok(&["skill", "group", "show", &group_id]);
    assert_eq!(after_remove["manual_member_count"], 2);
    assert_eq!(after_remove["member_count"], 2);

    // set：声明式覆盖手动成员（位置参数 + stdin 换行文本）。
    let set = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "member",
            "set",
            "Member Lab",
            "beta-skill",
            "--members-stdin",
        ],
        Some("alpha-skill\r\n beta-skill \n\n"),
    );
    assert_eq!(
        ids_in(json_array(&set, "added"), "asset_id"),
        vec![seeded.alpha_id.clone(), seeded.beta_id.clone()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    );
    assert!(!json_array(&set, "removed").is_empty());
    assert_eq!(
        ids_in(json_array(&set, "removed"), "asset_id"),
        sorted_pair(&seeded.shared_alpha_id, &seeded.shared_beta_id)
    );
    // 前序 remove 已移除 alpha/beta，本次全部为新增；`beta-skill` 在位置参数与 stdin 中去重。
    assert!(json_array(&set, "unchanged").is_empty());
    assert_eq!(json_array(&set, "added").len(), 2);
    // 冲突双方被移除后 name_conflicts 为空。
    assert!(json_array(&set, "name_conflicts").is_empty());

    let after_set = sandbox.run_json_ok(&["skill", "group", "show", &group_id]);
    assert_eq!(after_set["manual_member_count"], 2);
    assert_eq!(
        sorted_strings(&after_set["manual_asset_ids"]),
        sorted_pair(&seeded.alpha_id, &seeded.beta_id)
    );
    assert!(after_set["name_conflicts"].as_array().unwrap().is_empty());

    // set 空集且未带 --clear：校验失败且不修改现有成员。
    let empty_set = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "member",
            "set",
            "Member Lab",
            "--members-stdin",
        ],
        Some("  \n"),
    );
    assert_eq!(empty_set["error"]["code"], "INVALID_PARAMETER");
    let still = sandbox.run_json_ok(&["skill", "group", "show", &group_id]);
    assert_eq!(still["manual_member_count"], 2);

    // set 空集 + --clear：清空全部手动成员。
    let cleared = sandbox.run_json_ok_stdin(
        &[
            "skill",
            "group",
            "member",
            "set",
            &group_id,
            "--members-stdin",
            "--clear",
        ],
        Some(""),
    );
    assert!(json_array(&cleared, "added").is_empty());
    assert_eq!(
        ids_in(json_array(&cleared, "removed"), "asset_id"),
        sorted_pair(&seeded.alpha_id, &seeded.beta_id)
    );
    assert!(json_array(&cleared, "unchanged").is_empty());
    assert!(json_array(&cleared, "name_conflicts").is_empty());
    let after_clear = sandbox.run_json_ok(&["skill", "group", "show", &group_id]);
    assert_eq!(after_clear["member_count"], 0);
    assert_eq!(after_clear["manual_asset_ids"], json!([]));

    // --clear 与显式成员引用或非空 stdin 互斥，校验失败且不修改成员。
    let clear_with_refs = sandbox.run_failure_json(&[
        "skill",
        "group",
        "member",
        "set",
        &group_id,
        "alpha-skill",
        "--clear",
    ]);
    assert_eq!(clear_with_refs["error"]["code"], "INVALID_PARAMETER");
    let clear_with_stdin = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "member",
            "set",
            &group_id,
            "--members-stdin",
            "--clear",
        ],
        Some("alpha-skill\n"),
    );
    assert_eq!(clear_with_stdin["error"]["code"], "INVALID_PARAMETER");
    let still_cleared = sandbox.run_json_ok(&["skill", "group", "show", &group_id]);
    assert_eq!(still_cleared["manual_asset_ids"], json!([]));

    // add / remove 空引用集校验失败。
    let empty_add = sandbox.run_failure_json(&["skill", "group", "member", "add", "Member Lab"]);
    assert_eq!(empty_add["error"]["code"], "INVALID_PARAMETER");
    let empty_add_stdin = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "member",
            "add",
            "Member Lab",
            "--members-stdin",
        ],
        Some("\n\n"),
    );
    assert_eq!(empty_add_stdin["error"]["code"], "INVALID_PARAMETER");
    let empty_remove =
        sandbox.run_failure_json(&["skill", "group", "member", "remove", "Member Lab"]);
    assert_eq!(empty_remove["error"]["code"], "INVALID_PARAMETER");

    // 非法 JSON 输入。
    let bad_json = sandbox.run_failure_json_stdin(
        &[
            "skill",
            "group",
            "member",
            "add",
            "Member Lab",
            "--members-stdin",
        ],
        Some("[\"alpha-skill\","),
    );
    assert_eq!(bad_json["error"]["code"], "INVALID_PARAMETER");

    // 未知分组 / 未知 Skill。
    let missing_group = sandbox.run_failure_json(&[
        "skill",
        "group",
        "member",
        "add",
        "Missing Group",
        "alpha-skill",
    ]);
    assert_eq!(missing_group["error"]["code"], "GROUP_NOT_FOUND");
    let missing_skill = sandbox.run_failure_json(&[
        "skill",
        "group",
        "member",
        "add",
        "Member Lab",
        "no-such-skill",
    ]);
    assert_eq!(missing_skill["error"]["code"], "SKILL_NOT_FOUND");

    // 表格回执：摘要段落与同名冲突表，不输出裸 JSON。
    let add_table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "member",
        "add",
        "Member Lab",
        "alpha-skill",
        "Alpha Source:shared-name",
        "Beta Source:shared-name",
    ]);
    assert!(add_table.contains("Added"), "{add_table}");
    assert!(add_table.contains("alpha-skill"), "{add_table}");
    assert!(add_table.contains("Name conflicts"), "{add_table}");
    assert!(add_table.contains("shared-name"), "{add_table}");
    assert!(add_table.contains(&seeded.shared_alpha_id), "{add_table}");
    assert!(!add_table.contains("\"ok\""));

    let set_table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "member",
        "set",
        "Member Lab",
        "alpha-skill",
    ]);
    assert!(set_table.contains("Added"), "{set_table}");
    assert!(set_table.contains("Removed"), "{set_table}");
    assert!(set_table.contains("Unchanged"), "{set_table}");
    assert!(!set_table.contains("\"ok\""));

    let remove_table = sandbox.run_table_stdout(&[
        "skill",
        "group",
        "member",
        "remove",
        "Member Lab",
        "alpha-skill",
    ]);
    assert!(remove_table.contains("Removed"), "{remove_table}");
    assert!(remove_table.contains("Not present"), "{remove_table}");
    assert!(!remove_table.contains("\"ok\""));

    let member_list_table =
        sandbox.run_table_stdout(&["skill", "group", "member", "list", &group_id]);
    assert!(member_list_table.contains("Members"), "{member_list_table}");
    assert!(!member_list_table.contains("\"ok\""));
}

#[test]
fn group_show_and_mounts_preserve_identical_content_cross_source_members() {
    let sandbox = Sandbox::new();
    let root = sandbox._dir.path();
    let alpha_root = root.join("identical-alpha");
    let beta_root = root.join("identical-beta");
    // Exact identical SKILL.md content in both sources triggers content_hash deduplication in list_skills().
    write_skill(&alpha_root, "shared-identical", "Identical copy");
    write_skill(&beta_root, "shared-identical", "Identical copy");
    add_source(&sandbox, "Identical Alpha", &alpha_root);
    add_source(&sandbox, "Identical Beta", &beta_root);
    scan_skills(&sandbox);

    let created = sandbox.run_json_ok(&[
        "skill",
        "group",
        "create",
        "--name",
        "Identical Dynamic",
        "--source",
        "Identical Alpha",
        "--source",
        "Identical Beta",
    ]);
    assert_eq!(created["group"]["member_count"], 2);
    let conflicts = created["name_conflicts"]
        .as_array()
        .expect("name_conflicts array");
    assert_eq!(conflicts.len(), 1, "expected conflict: {created}");
    assert_eq!(conflicts[0]["link_name"], "shared-identical");
    assert_eq!(conflicts[0]["members"].as_array().unwrap().len(), 2);

    let shown = sandbox.run_json_ok(&["skill", "group", "show", "Identical Dynamic"]);
    let members = shown["members"].as_array().expect("members");
    assert_eq!(members.len(), 2);
    for member in members {
        assert_eq!(member["name"], "shared-identical");
        assert_ne!(member["source_name"], "—");
    }

    // Also verify mounting a dedup-hidden copy via a dynamic-rule group resolves
    // real skill/source identities in `skill group mount` and reports status in `skill mounts`.
    let beta_member_id = members
        .iter()
        .find(|member| member["source_name"] == "Identical Beta")
        .expect("Identical Beta member")["asset_id"]
        .as_str()
        .expect("beta asset_id")
        .to_string();
    let target_dir = root.join("target-identical");
    std::fs::create_dir_all(&target_dir).unwrap();
    let profile_payload = json!({
        "id": "custom-identical",
        "name": "Custom Identical",
        "app_kind": "custom",
        "target_provider_id": "custom",
        "target_paths": [target_dir.to_string_lossy()],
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
        .unwrap();
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query(
            "INSERT INTO skill_mount_targets (
                id, name, provider_id, strategy, target_dir,
                enabled, allow_remove, allow_overwrite, config_json, created_at, updated_at
             ) VALUES (?1, ?2, 'custom', 'symlink_to_source', ?3, 1, 0, 0, ?4, ?5, ?5)",
        )
        .bind("custom-identical")
        .bind("Custom Identical")
        .bind(target_dir.to_string_lossy().as_ref())
        .bind(profile_payload)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
    });

    sandbox.run_json_ok(&[
        "skill",
        "group",
        "create",
        "--name",
        "Only Beta",
        "--source",
        "Identical Beta",
    ]);
    let group_mount = sandbox.run_json_ok(&[
        "skill",
        "group",
        "mount",
        "Only Beta",
        "--profile",
        "custom-identical",
    ]);
    assert_eq!(group_mount["updated_count"], 1);
    let mounted_item = &group_mount["results"][0]["items"][0];
    assert_eq!(mounted_item["asset_id"], beta_member_id);
    assert_eq!(mounted_item["asset_name"], "shared-identical");
    assert_eq!(mounted_item["source_name"], "Identical Beta");

    let mounts = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom-identical"]);
    let rows = mounts.as_array().expect("mount status rows");
    assert_eq!(rows.len(), 1, "expected 1 status row: {rows:?}");
    assert_eq!(rows[0]["skill_name"], "shared-identical");
}

#[test]
fn group_member_add_auto_mounts_new_skill_on_mounted_profile() {
    let seeded = seed_two_sources();
    let sandbox = &seeded.sandbox;
    let target_dir = sandbox._dir.path().join("target-auto-mount");
    std::fs::create_dir_all(&target_dir).expect("create target dir");
    let profile_payload = json!({
        "id": "custom-auto-mount",
        "name": "Custom Auto Mount",
        "app_kind": "custom",
        "target_provider_id": "custom",
        "target_paths": [target_dir.to_string_lossy()],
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
        .unwrap();
    let url = format!("sqlite://{}", sandbox.db.display());
    runtime.block_on(async {
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        sqlx::query(
            "INSERT INTO skill_mount_targets (
                id, name, provider_id, strategy, target_dir,
                enabled, allow_remove, allow_overwrite, config_json, created_at, updated_at
             ) VALUES (?1, ?2, 'custom', 'symlink_to_source', ?3, 1, 0, 0, ?4, ?5, ?5)",
        )
        .bind("custom-auto-mount")
        .bind("Custom Auto Mount")
        .bind(target_dir.to_string_lossy().as_ref())
        .bind(profile_payload)
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();
    });

    sandbox.run_json_ok(&[
        "skill",
        "group",
        "create",
        "--name",
        "Auto Mount Lab",
        "--member",
        &seeded.alpha_id,
    ]);
    let mounted = sandbox.run_json_ok(&[
        "skill",
        "group",
        "mount",
        "Auto Mount Lab",
        "--profile",
        "custom-auto-mount",
    ]);
    assert_eq!(mounted["updated_count"], 1);
    assert!(std::fs::symlink_metadata(target_dir.join("alpha-skill")).is_ok());

    let added = sandbox.run_json_ok(&[
        "skill",
        "group",
        "member",
        "add",
        "Auto Mount Lab",
        &seeded.beta_id,
    ]);
    assert_eq!(added["added"].as_array().unwrap().len(), 1);
    assert!(std::fs::symlink_metadata(target_dir.join("beta-skill"))
        .expect("beta-skill symlink should be auto-created")
        .file_type()
        .is_symlink());

    let mounts = sandbox.run_json_ok(&["skill", "mounts", "--profile", "custom-auto-mount"]);
    let rows = mounts.as_array().expect("mount status rows");
    let beta_row = rows
        .iter()
        .find(|row| row["skill_name"] == "beta-skill")
        .expect("beta-skill should appear in skill mounts");
    assert_eq!(beta_row["state"], "mounted");
}
