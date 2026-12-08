use crate::backend::domain::TargetProfile;
use crate::backend::store::StoreResult;
use sqlx::SqlitePool;

use super::{
    codec::{decode_json_app, encode_json_app},
    sql,
};

pub async fn load_profiles_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<TargetProfile>> {
    let payloads = sqlx::query_scalar::<_, String>(sql::LIST_PROFILES)
        .bind(tenant_id)
        .fetch_all(pool)
        .await?;
    payloads
        .into_iter()
        .map(|payload| {
            let profile = decode_json_app(payload)?;
            Ok(normalize_legacy_profile_provider_id(profile))
        })
        .collect()
}

pub async fn load_profile_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    profile_id: &str,
) -> StoreResult<Option<TargetProfile>> {
    sqlx::query_scalar::<_, String>(sql::LOAD_PROFILE)
        .bind(tenant_id)
        .bind(profile_id)
        .fetch_optional(pool)
        .await?
        .map(|payload| {
            let profile = decode_json_app(payload)?;
            Ok(normalize_legacy_profile_provider_id(profile))
        })
        .transpose()
}

pub async fn upsert_profile_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    profile: &TargetProfile,
) -> StoreResult<()> {
    let profile = normalize_legacy_profile_provider_id(profile.clone());
    // #389 (ADR-0025): a target-profile write is an `asset_sources` write. Bump
    // once, in the same transaction, and only when the stored row actually
    // changed so idempotent startup normalization does not ring the doorbell.
    let mut tx = pool.begin().await?;
    let existing = match sqlx::query_scalar::<_, String>(sql::LOAD_PROFILE)
        .bind(tenant_id)
        .bind(&profile.id)
        .fetch_optional(&mut *tx)
        .await?
    {
        Some(payload) => {
            let stored: TargetProfile = decode_json_app(payload)?;
            Some(normalize_legacy_profile_provider_id(stored))
        }
        None => None,
    };
    sqlx::query(sql::UPSERT_PROFILE)
        .bind(tenant_id)
        .bind(&profile.id)
        .bind(encode_json_app(&profile)?)
        .execute(&mut *tx)
        .await?;
    let changed = match &existing {
        Some(stored) => !same_profile_content(stored, &profile),
        None => true,
    };
    if changed {
        crate::backend::store::bump_state_revision_sqlx(
            &mut *tx,
            tenant_id,
            crate::backend::domain::StateDomain::AssetSources,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Compare two target profiles for *business* content changes.
///
/// This is the single place that ignores derived, display-only fields: a later
/// ticket adds `display_target_paths` (a non-persisted wire projection that the
/// frontend round-trips back into `update_profile`). When that field lands,
/// clear it on both sides here so an otherwise unchanged save does not bump
/// `asset_sources` spuriously. Today `TargetProfile` has no such field, so a
/// whole-struct comparison is exact.
fn same_profile_content(a: &TargetProfile, b: &TargetProfile) -> bool {
    a == b
}

fn normalize_legacy_profile_provider_id(mut profile: TargetProfile) -> TargetProfile {
    if profile.target_provider_id.trim().is_empty() {
        profile.target_provider_id = profile
            .app_kind
            .map(|kind| format!("{kind:?}").to_lowercase())
            .unwrap_or_else(|| profile.id.clone());
    }
    profile
}

pub async fn delete_profile_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    profile_id: &str,
) -> StoreResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(sql::DELETE_APP_SHORTCUT_BY_PROFILE)
        .bind(tenant_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(sql::DELETE_ASSET_MOUNTS_BY_PROFILE)
        .bind(tenant_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(sql::DELETE_PROFILE)
        .bind(tenant_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await?;
    // #389 (ADR-0025): bump `asset_sources` in the same transaction as the
    // delete so cross-process deletion is observed without a partial window.
    crate::backend::store::bump_state_revision_sqlx(
        &mut *tx,
        tenant_id,
        crate::backend::domain::StateDomain::AssetSources,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "profile_repo_tests.rs"]
mod tests;
