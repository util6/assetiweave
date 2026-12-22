//! #389 迁移回归：一次性纠偏内置目标 Profile 的错误 `@config/...` 默认锚点。
//!
//! 迁移是纯 SQL，测试通过 `include_str!` 原样执行迁移文本（与迁移注册完全一致的
//! SQL），针对真实 `profiles(tenant_id, id, payload)` 形状的 payload JSON 断言：
//! 仅精确等于内置错误默认值的单路径记录被纠正为 XDG / `~/.cursor` 锚点，多路径
//! 与用户自定义路径保持原样，其余 payload 字段逐字段保留，且迁移幂等。

use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Row, SqlitePool};

/// #389 迁移原文；测试通过与迁移注册完全相同的 SQL 文本执行。
const MIGRATION_389_SQL: &str = include_str!(
    "../../../asset_core/migrations/20261208000001_fix_builtin_target_profile_anchors.sql"
);

/// 真实 `profiles` 表形状（`assets` 目录族经 20260627000002 收敛为
/// `(tenant_id, id, payload)`），逐字对齐。
const LEGACY_PROFILES_DDL: &str = r#"
CREATE TABLE profiles (
    tenant_id TEXT NOT NULL DEFAULT 'default',
    id        TEXT NOT NULL,
    payload   TEXT NOT NULL,
    PRIMARY KEY (tenant_id, id)
);
"#;

/// 构造一份可完整反序列化为 `TargetProfile` 的 payload，仅 `target_paths` 可变。
fn profile_payload(id: &str, name: &str, target_paths: &[&str]) -> String {
    json!({
        "id": id,
        "name": name,
        "app_kind": null,
        "target_provider_id": "",
        "target_paths": target_paths,
        "supported_kinds": ["skill"],
        "deployment_strategy": "symlink_to_source",
        "enabled": true,
        "include": {
            "kinds": ["skill"],
            "tags": [],
            "groups": [],
            "sources": [],
            "path_patterns": ["**/*.md"]
        },
        "exclude": {
            "kinds": ["memory"],
            "tags": ["draft"],
            "groups": [],
            "sources": [],
            "path_patterns": []
        },
        "safety": { "allow_remove": true, "allow_overwrite": false }
    })
    .to_string()
}

async fn legacy_pool() -> SqlitePool {
    // 单连接保证 `sqlite::memory:` 全程落在同一个内存库上。
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("open in-memory sqlite");
    sqlx::raw_sql(LEGACY_PROFILES_DDL)
        .execute(&pool)
        .await
        .expect("create legacy profiles table");
    pool
}

async fn seed(pool: &SqlitePool, tenant_id: &str, id: &str, name: &str, target_paths: &[&str]) {
    sqlx::query("INSERT INTO profiles (tenant_id, id, payload) VALUES (?, ?, ?)")
        .bind(tenant_id)
        .bind(id)
        .bind(profile_payload(id, name, target_paths))
        .execute(pool)
        .await
        .expect("seed profile row");
}

async fn apply_migration(pool: &SqlitePool) {
    sqlx::raw_sql(MIGRATION_389_SQL)
        .execute(pool)
        .await
        .expect("apply #389 anchor-fix migration");
}

async fn load_payload(pool: &SqlitePool, tenant_id: &str, id: &str) -> Value {
    let raw: String = sqlx::query("SELECT payload FROM profiles WHERE tenant_id = ? AND id = ?")
        .bind(tenant_id)
        .bind(id)
        .fetch_one(pool)
        .await
        .map(|row| row.get::<String, _>("payload"))
        .expect("load profile payload");
    serde_json::from_str(&raw).expect("payload must be valid JSON")
}

async fn target_paths_of(pool: &SqlitePool, tenant_id: &str, id: &str) -> Value {
    load_payload(pool, tenant_id, id).await["target_paths"].clone()
}

#[tokio::test]
async fn corrects_opencode_bad_default_to_xdg_anchor() {
    let pool = legacy_pool().await;
    seed(
        &pool,
        "default",
        "opencode",
        "OpenCode",
        &["@config/opencode/skills"],
    )
    .await;

    apply_migration(&pool).await;

    assert_eq!(
        target_paths_of(&pool, "default", "opencode").await,
        json!(["~/.config/opencode/skills"])
    );
}

#[tokio::test]
async fn corrects_cursor_bad_default_to_home_anchor() {
    let pool = legacy_pool().await;
    seed(
        &pool,
        "default",
        "cursor",
        "Cursor",
        &["@config/Cursor/skills"],
    )
    .await;

    apply_migration(&pool).await;

    assert_eq!(
        target_paths_of(&pool, "default", "cursor").await,
        json!(["~/.cursor/skills"])
    );
}

#[tokio::test]
async fn leaves_user_customized_single_path_untouched() {
    let pool = legacy_pool().await;
    let custom = ["~/my/custom/opencode-skills"];
    seed(&pool, "default", "opencode", "OpenCode", &custom).await;

    apply_migration(&pool).await;

    assert_eq!(
        target_paths_of(&pool, "default", "opencode").await,
        json!(custom)
    );
}

#[tokio::test]
async fn leaves_multi_path_configuration_untouched() {
    let pool = legacy_pool().await;
    let multi = ["@config/Cursor/skills", "~/.cursor/skills"];
    seed(&pool, "default", "cursor", "Cursor", &multi).await;

    apply_migration(&pool).await;

    assert_eq!(
        target_paths_of(&pool, "default", "cursor").await,
        json!(multi),
        "json_array_length = 1 guard must skip multi-path configurations"
    );
}

#[tokio::test]
async fn corrects_bad_default_across_all_tenants() {
    let pool = legacy_pool().await;
    seed(
        &pool,
        "tenant-b",
        "opencode",
        "OpenCode",
        &["@config/opencode/skills"],
    )
    .await;

    apply_migration(&pool).await;

    assert_eq!(
        target_paths_of(&pool, "tenant-b", "opencode").await,
        json!(["~/.config/opencode/skills"]),
        "WHERE deliberately has no tenant filter, so non-default tenants must be fixed too"
    );
}

#[tokio::test]
async fn migration_is_idempotent() {
    let pool = legacy_pool().await;
    seed(
        &pool,
        "default",
        "opencode",
        "OpenCode",
        &["@config/opencode/skills"],
    )
    .await;
    seed(
        &pool,
        "default",
        "cursor",
        "Cursor",
        &["@config/Cursor/skills"],
    )
    .await;

    apply_migration(&pool).await;
    let opencode_once = load_payload(&pool, "default", "opencode").await;
    let cursor_once = load_payload(&pool, "default", "cursor").await;

    apply_migration(&pool).await;
    let opencode_twice = load_payload(&pool, "default", "opencode").await;
    let cursor_twice = load_payload(&pool, "default", "cursor").await;

    assert_eq!(
        opencode_once, opencode_twice,
        "second run must not mutate opencode"
    );
    assert_eq!(
        cursor_once, cursor_twice,
        "second run must not mutate cursor"
    );
}

#[tokio::test]
async fn preserves_rest_of_payload_and_deserializes_into_target_profile() {
    use crate::domain::TargetProfile;

    let pool = legacy_pool().await;
    seed(
        &pool,
        "default",
        "opencode",
        "OpenCode",
        &["@config/opencode/skills"],
    )
    .await;

    apply_migration(&pool).await;

    let raw = load_payload(&pool, "default", "opencode").await.to_string();
    let profile: TargetProfile = serde_json::from_str(&raw)
        .expect("migrated payload must still deserialize into TargetProfile");

    assert_eq!(profile.id, "opencode");
    assert_eq!(profile.name, "OpenCode");
    assert_eq!(
        profile.target_paths,
        vec!["~/.config/opencode/skills".to_string()]
    );
    assert!(profile.enabled);
    assert_eq!(profile.include.path_patterns, vec!["**/*.md".to_string()]);
    assert_eq!(profile.exclude.tags, vec!["draft".to_string()]);
    assert!(profile.safety.allow_remove);
    assert!(!profile.safety.allow_overwrite);
}
