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
    let mut profile = normalize_legacy_profile_provider_id(profile.clone());
    // #389 / ADR-0020: `display_target_paths` is a read-only projection resolved
    // at read boundaries. Never let a round-tripped host path reach
    // `profiles.payload` (`skip_serializing_if` is only a secondary guard).
    profile.display_target_paths.clear();
    // #389 (ADR-0025): a target-profile write is an `asset_sources` write. Check
    // whether the normalized stored row actually changed before executing the
    // UPSERT so an unchanged save or idempotent startup normalization neither
    // writes SQLite nor bumps `asset_sources`.
    let mut tx = pool.begin().await?;
    let existing = match sqlx::query_scalar::<_, String>(sql::LOAD_PROFILE)
        .bind(tenant_id)
        .bind(&profile.id)
        .fetch_optional(&mut *tx)
        .await?
    {
        Some(payload) => {
            let mut stored: TargetProfile = decode_json_app(payload)?;
            stored = normalize_legacy_profile_provider_id(stored);
            stored.display_target_paths.clear();
            Some(stored)
        }
        None => None,
    };
    if existing.as_ref() == Some(&profile) {
        return Ok(());
    }
    sqlx::query(sql::UPSERT_PROFILE)
        .bind(tenant_id)
        .bind(&profile.id)
        .bind(encode_json_app(&profile)?)
        .execute(&mut *tx)
        .await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        tenant_id,
        crate::backend::domain::StateDomain::AssetSources,
    )
    .await?;
    tx.commit().await?;
    Ok(())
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
    let deleted = sqlx::query(sql::DELETE_PROFILE)
        .bind(tenant_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    // #389 (ADR-0025): bump `asset_sources` in the same transaction as the
    // delete so cross-process deletion is observed without a partial window —
    // and only when a profile row actually disappeared, so a no-op delete does
    // not ring the doorbell.
    if deleted > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            tenant_id,
            crate::backend::domain::StateDomain::AssetSources,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "profile_repo_tests.rs"]
mod tests;
