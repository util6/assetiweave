//! #254 迁移回归：`local_model_bindings.action` 升级为三态
//! `('auto', 'rebind', 'ignore')`。
//!
//! 迁移在 SQLite 上必须靠重建表实现，因此这里先手工还原旧版 DDL
//! （20261122000001 第 35-45 行），再原样执行新迁移 SQL，断言既有人工行逐字段
//! 无损、主键与 CHECK 行为符合三态契约，且迁移不越权收敛价格表数据。

use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Row, SqlitePool};

/// #254 迁移原文；测试通过与迁移注册完全相同的 SQL 文本执行。
const MIGRATION_254_SQL: &str =
    include_str!("../../migrations/20261125000001_local_model_bindings_auto_action.sql");

/// 旧版 `local_model_bindings` DDL，逐字对齐 20261122000001（二态 CHECK）。
const LEGACY_BINDINGS_DDL: &str = r#"
CREATE TABLE local_model_bindings (
    tenant_id            TEXT NOT NULL,
    raw_model_norm       TEXT NOT NULL,
    raw_model            TEXT NOT NULL,
    provider             TEXT NOT NULL DEFAULT '',
    action               TEXT NOT NULL CHECK (action IN ('rebind', 'ignore')),
    target_base_model_id TEXT,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    PRIMARY KEY (tenant_id, raw_model_norm)
);
"#;

async fn legacy_pool_with_manual_rows() -> SqlitePool {
    // 单连接保证 `sqlite::memory:` 全程落在同一个内存库上。
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("open in-memory sqlite");

    sqlx::raw_sql(LEGACY_BINDINGS_DDL)
        .execute(&pool)
        .await
        .expect("create legacy bindings table");

    sqlx::raw_sql(
        r#"
        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (
            'tenant-a', 'gemini-4-neon-high', 'Gemini 4 Neon (High)', 'google', 'rebind',
            'gemini-4-neon', '2026-11-01T08:09:10Z', '2026-11-02T03:04:05Z'
        );

        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (
            'tenant-a', 'bad-model-with-quotes', 'Bad "Model" {draft}', '', 'ignore',
            NULL, '2026-11-03T00:00:00Z', '2026-11-04T12:00:00Z'
        );
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed manual rebind and ignore rows");

    pool
}

struct BindingRow {
    tenant_id: String,
    raw_model_norm: String,
    raw_model: String,
    provider: String,
    action: String,
    target_base_model_id: Option<String>,
    created_at: String,
    updated_at: String,
}

async fn load_binding_row(pool: &SqlitePool, tenant_id: &str, raw_model_norm: &str) -> BindingRow {
    let row = sqlx::query(
        r#"
        SELECT tenant_id, raw_model_norm, raw_model, provider, action,
               target_base_model_id, created_at, updated_at
        FROM local_model_bindings
        WHERE tenant_id = ? AND raw_model_norm = ?
        "#,
    )
    .bind(tenant_id)
    .bind(raw_model_norm)
    .fetch_one(pool)
    .await
    .expect("load binding row");

    BindingRow {
        tenant_id: row.get("tenant_id"),
        raw_model_norm: row.get("raw_model_norm"),
        raw_model: row.get("raw_model"),
        provider: row.get("provider"),
        action: row.get("action"),
        target_base_model_id: row.get("target_base_model_id"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

#[tokio::test]
async fn upgrade_preserves_manual_rows_verbatim_and_accepts_auto() {
    let pool = legacy_pool_with_manual_rows().await;

    sqlx::raw_sql(MIGRATION_254_SQL)
        .execute(&pool)
        .await
        .expect("apply #254 bindings rebuild migration");

    let rebind = load_binding_row(&pool, "tenant-a", "gemini-4-neon-high").await;
    assert_eq!(rebind.tenant_id, "tenant-a");
    assert_eq!(rebind.raw_model_norm, "gemini-4-neon-high");
    assert_eq!(rebind.raw_model, "Gemini 4 Neon (High)");
    assert_eq!(rebind.provider, "google");
    assert_eq!(rebind.action, "rebind");
    assert_eq!(
        rebind.target_base_model_id.as_deref(),
        Some("gemini-4-neon")
    );
    assert_eq!(rebind.created_at, "2026-11-01T08:09:10Z");
    assert_eq!(rebind.updated_at, "2026-11-02T03:04:05Z");

    let ignore = load_binding_row(&pool, "tenant-a", "bad-model-with-quotes").await;
    assert_eq!(ignore.tenant_id, "tenant-a");
    assert_eq!(ignore.raw_model_norm, "bad-model-with-quotes");
    assert_eq!(ignore.raw_model, "Bad \"Model\" {draft}");
    assert_eq!(ignore.provider, "");
    assert_eq!(ignore.action, "ignore");
    assert_eq!(ignore.target_base_model_id, None);
    assert_eq!(ignore.created_at, "2026-11-03T00:00:00Z");
    assert_eq!(ignore.updated_at, "2026-11-04T12:00:00Z");

    // 三态扩展生效：auto 行（含脏文本未归并的 NULL 目标）可以落表。
    sqlx::raw_sql(
        r#"
        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (
            'tenant-b', 'gemini-4-neon-xhigh', 'Gemini 4 Neon (XHigh)', 'google', 'auto',
            'gemini-4-neon', '2026-11-25T00:00:00Z', '2026-11-25T00:00:00Z'
        );

        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (
            'tenant-b', 'dirty-placeholder', '???', '', 'auto',
            NULL, '2026-11-25T00:00:01Z', '2026-11-25T00:00:01Z'
        );
        "#,
    )
    .execute(&pool)
    .await
    .expect("auto rows must be accepted after the CHECK upgrade");

    let auto = load_binding_row(&pool, "tenant-b", "gemini-4-neon-xhigh").await;
    assert_eq!(auto.action, "auto");
    assert_eq!(auto.target_base_model_id.as_deref(), Some("gemini-4-neon"));

    let auto_unmerged = load_binding_row(&pool, "tenant-b", "dirty-placeholder").await;
    assert_eq!(auto_unmerged.action, "auto");
    assert_eq!(auto_unmerged.target_base_model_id, None);

    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM local_model_bindings")
        .fetch_one(&pool)
        .await
        .expect("count bindings");
    assert_eq!(total, 4, "two migrated + two new auto rows");
}

#[tokio::test]
async fn rebuilt_table_keeps_check_and_primary_key_guards() {
    let pool = legacy_pool_with_manual_rows().await;
    sqlx::raw_sql(MIGRATION_254_SQL)
        .execute(&pool)
        .await
        .expect("apply #254 bindings rebuild migration");

    let bogus = sqlx::query(
        r#"
        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES ('tenant-a', 'bogus-action', 'bogus', '', 'bogus', NULL, 'now', 'now')
        "#,
    )
    .execute(&pool)
    .await
    .expect_err("unknown action must still violate the CHECK constraint");
    assert!(
        bogus.to_string().contains("CHECK"),
        "expected CHECK violation, got: {bogus}"
    );

    let duplicate = sqlx::query(
        r#"
        INSERT INTO local_model_bindings (
            tenant_id, raw_model_norm, raw_model, provider, action,
            target_base_model_id, created_at, updated_at
        ) VALUES (
            'tenant-a', 'gemini-4-neon-high', 'dup', 'google', 'auto',
            'gemini-4-neon', 'now', 'now'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect_err("primary key (tenant_id, raw_model_norm) must stay enforced");
    assert!(
        duplicate.to_string().to_lowercase().contains("unique"),
        "expected PRIMARY KEY violation, got: {duplicate}"
    );
}

#[test]
fn migration_leaves_pricing_convergence_to_the_runtime_calibration() {
    assert!(
        !MIGRATION_254_SQL.contains("local_model_pricing"),
        "#254 schema migration must not converge pricing rows; \
         canonicalization belongs to the Rust calibration service"
    );
}
