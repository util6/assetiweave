use crate::mounting::AppShortcut;
use crate::mounting::{AppKind, TargetProfile};
use asset_core::contracts::shortcut_icons::AppShortcutIconSvg;
use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{sqlite::SqliteRow, Row as SqlxRow, SqlitePool};
use std::collections::HashMap;

use asset_core::db::codec::{decode_json_app, encode_enum_app, encode_json_app};

const LIST_APP_SHORTCUTS: &str = r#"
SELECT id, display_icon, icon_svg, accent_color, shortcut_enabled, name, provider_id, config_json
FROM skill_mount_targets
WHERE shortcut_enabled = 1
ORDER BY shortcut_sort_order ASC, id ASC
"#;

const LIST_APP_SHORTCUT_SETTINGS: &str = r#"
SELECT id, name, provider_id, config_json, display_icon, icon_svg, accent_color,
       shortcut_enabled, shortcut_sort_order
FROM skill_mount_targets
ORDER BY shortcut_sort_order ASC, id ASC
"#;

const UPDATE_TARGET_SHORTCUT: &str = r#"
UPDATE skill_mount_targets
SET display_icon = ?2,
    icon_svg = ?3,
    accent_color = ?4,
    shortcut_enabled = ?5,
    shortcut_sort_order = ?6,
    updated_at = ?7
WHERE id = ?1
"#;

#[allow(dead_code)]
pub async fn seed_app_shortcuts_sqlx(
    pool: &SqlitePool,
    shortcuts: &[(&str, &str, &str, bool)],
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    for (sort_order, (profile_id, display_icon, accent_color, enabled)) in
        shortcuts.iter().enumerate()
    {
        sqlx::query(UPDATE_TARGET_SHORTCUT)
            .bind(profile_id)
            .bind(display_icon)
            .bind(Option::<String>::None)
            .bind(accent_color)
            .bind(if *enabled { 1 } else { 0 })
            .bind(sort_order as i32)
            .bind(&now)
            .execute(pool)
            .await
            .map_err(|error| StoreError::External(error.to_string()))?;
    }
    Ok(())
}

pub async fn ensure_default_app_shortcuts_sqlx(
    pool: &SqlitePool,
    shortcuts: &[(&str, &str, &str, bool)],
) -> StoreResult<()> {
    let rows = sqlx::query("SELECT id, display_icon, shortcut_sort_order FROM skill_mount_targets")
        .fetch_all(pool)
        .await
        .map_err(|error| StoreError::External(error.to_string()))?;

    let mut current_icons = HashMap::with_capacity(rows.len());
    let mut max_order: i32 = -1;
    for row in rows {
        let id: String = row
            .try_get(0)
            .map_err(|error| StoreError::External(error.to_string()))?;
        let display_icon: String = row
            .try_get(1)
            .map_err(|error| StoreError::External(error.to_string()))?;
        let sort_order: i32 = row
            .try_get(2)
            .map_err(|error| StoreError::External(error.to_string()))?;
        if !display_icon.is_empty() && sort_order < 9999 && sort_order > max_order {
            max_order = sort_order;
        }
        current_icons.insert(id, display_icon);
    }

    let mut next_sort_order = max_order + 1;
    let now = Utc::now().to_rfc3339();
    for (profile_id, display_icon, accent_color, enabled) in shortcuts {
        let Some(existing_icon) = current_icons.get(*profile_id) else {
            continue;
        };
        if !existing_icon.is_empty() {
            continue;
        }
        sqlx::query(UPDATE_TARGET_SHORTCUT)
            .bind(profile_id)
            .bind(display_icon)
            .bind(Option::<String>::None)
            .bind(accent_color)
            .bind(if *enabled { 1 } else { 0 })
            .bind(next_sort_order)
            .bind(&now)
            .execute(pool)
            .await
            .map_err(|error| StoreError::External(error.to_string()))?;
        next_sort_order += 1;
    }
    Ok(())
}

pub async fn load_app_shortcuts_sqlx(pool: &SqlitePool) -> StoreResult<Vec<AppShortcut>> {
    let rows = sqlx::query(LIST_APP_SHORTCUTS)
        .fetch_all(pool)
        .await
        .map_err(|error| StoreError::External(error.to_string()))?;
    rows.iter().map(map_sqlx_app_shortcut).collect()
}

pub async fn load_app_shortcut_settings_sqlx(pool: &SqlitePool) -> StoreResult<Vec<AppShortcut>> {
    let rows = sqlx::query(LIST_APP_SHORTCUT_SETTINGS)
        .fetch_all(pool)
        .await
        .map_err(|error| StoreError::External(error.to_string()))?;
    rows.iter().map(map_sqlx_app_shortcut_setting).collect()
}

pub async fn save_app_shortcuts_sqlx(
    pool: &SqlitePool,
    shortcuts: &[AppShortcut],
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    for (sort_order, shortcut) in shortcuts.iter().enumerate() {
        let icon_svg = shortcut
            .icon_svg
            .as_ref()
            .map(encode_json_app)
            .transpose()?;
        sqlx::query(UPDATE_TARGET_SHORTCUT)
            .bind(&shortcut.profile_id)
            .bind(&shortcut.display_icon)
            .bind(icon_svg)
            .bind(&shortcut.accent_color)
            .bind(if shortcut.enabled { 1 } else { 0 })
            .bind(sort_order as i32)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(|error| StoreError::External(error.to_string()))?;
    }
    if !shortcuts.is_empty() {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Skills,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit()
        .await
        .map_err(|error| StoreError::External(error.to_string()))?;
    Ok(())
}

fn decode_icon_svg_sqlx(value: Option<String>) -> StoreResult<Option<AppShortcutIconSvg>> {
    value.map(decode_json_app).transpose()
}

fn resolve_app_kind(provider_id: &str, config_json: &str) -> StoreResult<String> {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(config_json) {
        if value
            .as_object()
            .is_some_and(|map| map.contains_key("id") && map.contains_key("supported_kinds"))
        {
            if let Ok(profile) = serde_json::from_value::<TargetProfile>(value) {
                return encode_enum_app(profile.app_kind.unwrap_or(AppKind::Custom));
            }
        }
    }
    let kind =
        serde_json::from_value::<AppKind>(serde_json::Value::String(provider_id.to_string()))
            .unwrap_or(AppKind::Custom);
    encode_enum_app(kind)
}

fn map_sqlx_app_shortcut(row: &SqliteRow) -> StoreResult<AppShortcut> {
    let profile_id: String = row
        .try_get(0)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let display_icon: String = row
        .try_get(1)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let icon_svg = decode_icon_svg_sqlx(
        row.try_get(2)
            .map_err(|error| StoreError::External(error.to_string()))?,
    )?;
    let accent_color: String = row
        .try_get(3)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let enabled = row
        .try_get::<i64, _>(4)
        .map_err(|error| StoreError::External(error.to_string()))?
        == 1;
    let profile_name: String = row
        .try_get(5)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let provider_id: String = row
        .try_get(6)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let config_json: String = row
        .try_get(7)
        .map_err(|error| StoreError::External(error.to_string()))?;
    Ok(AppShortcut {
        profile_id,
        profile_name,
        app_kind: resolve_app_kind(&provider_id, &config_json)?,
        display_icon,
        icon_svg,
        accent_color,
        enabled,
    })
}

fn map_sqlx_app_shortcut_setting(row: &SqliteRow) -> StoreResult<AppShortcut> {
    let profile_id: String = row
        .try_get(0)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let profile_name: String = row
        .try_get(1)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let provider_id: String = row
        .try_get(2)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let config_json: String = row
        .try_get(3)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let display_icon_raw: String = row
        .try_get(4)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let icon_svg = decode_icon_svg_sqlx(
        row.try_get(5)
            .map_err(|error| StoreError::External(error.to_string()))?,
    )?;
    let accent_color_raw: String = row
        .try_get(6)
        .map_err(|error| StoreError::External(error.to_string()))?;
    let enabled = row
        .try_get::<i64, _>(7)
        .map_err(|error| StoreError::External(error.to_string()))?
        == 1;

    Ok(AppShortcut {
        profile_id,
        app_kind: resolve_app_kind(&provider_id, &config_json)?,
        display_icon: if display_icon_raw.is_empty() {
            profile_name.chars().next().unwrap_or('?').to_string()
        } else {
            display_icon_raw
        },
        icon_svg,
        accent_color: if accent_color_raw.is_empty() {
            "#8c909f".to_string()
        } else {
            accent_color_raw
        },
        enabled,
        profile_name,
    })
}

#[cfg(test)]
#[path = "shortcut_repo_tests.rs"]
mod tests;
