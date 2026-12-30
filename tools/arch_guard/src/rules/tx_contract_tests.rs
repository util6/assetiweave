use std::fs;
use std::path::Path;

use super::{check_tx_contract, scan_tx_contract_in_ast};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_satisfies_tx_contract() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_tx_contract(&snapshot);
    assert!(report.scanned_files > 0);
    assert!(
        report.violations.is_empty(),
        "unexpected tx_contract violations: {:?}",
        report.violations
    );
}

#[test]
fn rejects_tx_helpers_taking_transaction_generic() {
    let sample = r#"
pub async fn purge_stream_history_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    stream_id: &str,
) -> StoreResult<()> {
    Ok(())
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_tx_contract_in_ast(&ast, "backend/conversations/src/service.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "tx-fn-takes-transaction");
    assert!(violations[0].message.contains("SqliteConnection"));
}

#[test]
fn rejects_tx_helpers_calling_bump_state_revision_sqlx() {
    let sample = r#"
pub async fn set_asset_mount_tx(
    conn: &mut sqlx::SqliteConnection,
) -> StoreResult<()> {
    crate::store::bump_state_revision_sqlx(conn, StateDomain::Skills).await?;
    Ok(())
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_tx_contract_in_ast(&ast, "backend/skills/src/mounting/mount_repo.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "tx-fn-bumps-revision");
    assert!(violations[0].message.contains("begin_immediate"));
}

#[test]
fn rejects_wrapped_transaction_type_and_impl_method_tx_helpers() {
    let sample = r#"
impl Repo {
    pub async fn nested_tx(
        &self,
        maybe_tx: Option<&mut Transaction<'_, Sqlite>>,
    ) -> StoreResult<()> {
        let _ = maybe_tx;
        Ok(())
    }
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_tx_contract_in_ast(&ast, "backend/skills/src/repo.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "tx-fn-takes-transaction");
}

#[test]
fn allows_clean_tx_helpers_and_ignores_cfg_test_comments_and_strings() {
    let sample = r#"
pub async fn upsert_row_tx(conn: &mut sqlx::SqliteConnection) -> StoreResult<()> {
    // bump_state_revision_sqlx(conn, StateDomain::Skills)
    let _msg = "bump_state_revision_sqlx(conn, StateDomain::Skills)";
    sqlx::query("SELECT 1").execute(&mut *conn).await?;
    Ok(())
}

pub async fn orchestrate_write(pool: &sqlx::SqlitePool) -> StoreResult<()> {
    let mut tx = begin_immediate(pool).await?;
    upsert_row_tx(&mut *tx).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Skills).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
async fn fake_tx(tx: &mut Transaction<'_, Sqlite>) {
    bump_state_revision_sqlx(tx, StateDomain::Skills).await.unwrap();
}

#[cfg(test)]
mod tests {
    async fn fake_mod_tx(tx: &mut Transaction<'_, Sqlite>) {
        bump_state_revision_sqlx(tx, StateDomain::Skills).await.unwrap();
    }
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_tx_contract_in_ast(&ast, "backend/skills/src/catalog/clean.rs");
    assert!(violations.is_empty(), "violations: {:?}", violations);
}

#[test]
fn snapshot_skips_test_only_files_and_catches_production_violations() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/skills/src/lib.rs",
        "#[cfg(test)]\n#[path = \"lib_tests.rs\"]\nmod tests;\npub async fn bad_tx(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) {}\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/lib_tests.rs",
        "pub async fn helper_tx(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>) { bump_state_revision_sqlx(tx).await; }\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_tx_contract(&snapshot);
    assert_eq!(
        report.violations.len(),
        1,
        "violations: {:?}",
        report.violations
    );
    assert_eq!(report.violations[0].file, "backend/skills/src/lib.rs");
    assert_eq!(report.violations[0].rule, "tx-fn-takes-transaction");
}
