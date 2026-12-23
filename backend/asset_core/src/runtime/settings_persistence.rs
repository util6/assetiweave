use crate::contracts::InfraError;
use crate::contracts::InfraResult;
use crate::runtime::app_settings::{
    canonicalize_settings, AppLocale, AppSettingsDocument, AppSettingsFile, BackendSettings,
    SETTINGS_SCHEMA_VERSION,
};
use crate::runtime::app_settings_io::default_document;
use crate::runtime::app_settings_io::{
    app_settings_paths, app_settings_paths_at, ensure_settings_dirs, read_settings_document,
};
use serde_json::Value;

pub async fn get_app_settings_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<AppSettingsFile> {
    get_app_settings_with_home_sqlx(pool, None).await
}

pub async fn get_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let settings = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    Ok(paths.into_file(settings))
}

pub async fn save_app_settings_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_with_home_sqlx(pool, settings, None).await
}

pub async fn save_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_inner(pool, false, settings, explicit_home).await
}

/// Settings save that also bumps the `settings` state revision (#345 / ADR-0027).
///
/// Used by the business boundary (`AppService::save_app_settings`); internal
/// startup/agent-market writes keep the plain variant and bump nothing.
pub async fn save_app_settings_with_revision_and_home_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_inner(pool, true, settings, explicit_home).await
}

async fn save_app_settings_inner(
    pool: &sqlx::SqlitePool,
    bump_revision: bool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let settings = canonicalize_settings(settings)?;
    // Validate known typed slices
    let typed = BackendSettings::from_value(&settings)?;
    // Merge known typed slices into the raw document to ensure unknown fields round-trip
    let document = AppSettingsDocument::new(settings);
    let merged = typed.merge_into_document(document)?;

    if bump_revision {
        crate::db::save_app_settings_with_revision_sqlx(
            pool,
            SETTINGS_SCHEMA_VERSION,
            &merged.settings,
        )
        .await?;
    } else {
        crate::db::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &merged.settings).await?;
    }
    let persisted = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    let canonical = canonicalize_settings(persisted)?;
    Ok(paths.into_file(canonical))
}

pub async fn initialize_app_locale_sqlx(
    pool: &sqlx::SqlitePool,
    locale: AppLocale,
) -> InfraResult<AppSettingsFile> {
    initialize_app_locale_with_home_sqlx(pool, locale, None).await
}

pub async fn initialize_app_locale_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    locale: AppLocale,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let _ = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    let settings = crate::db::initialize_app_locale_sqlx(pool, locale.as_str()).await?;
    let canonical = canonicalize_settings(settings)?;
    Ok(paths.into_file(canonical))
}

pub async fn read_app_settings_value_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    load_or_import_app_settings_sqlx(pool).await
}

/// Pure read-only settings load: never creates directories, never imports or writes back.
pub async fn load_app_settings_readonly_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    if let Some((schema_version, stored)) = crate::db::load_app_settings_sqlx(pool).await? {
        if schema_version > SETTINGS_SCHEMA_VERSION {
            return Err(InfraError::Validation(format!(
                "settings schema version {schema_version} is newer than supported version {SETTINGS_SCHEMA_VERSION}"
            )));
        }
        return canonicalize_settings(stored);
    }
    canonicalize_settings(default_document().settings)
}

/// Pure read-only variant of `get_app_settings_with_home_sqlx` with zero filesystem or DB writes.
pub async fn get_app_settings_readonly_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    let settings = load_app_settings_readonly_sqlx(pool).await?;
    Ok(paths.into_file(settings))
}

/// Load the authoritative SQLite settings row. The legacy JSON document is
/// consulted exactly once, only when the row does not exist yet.
pub async fn load_or_import_app_settings_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    load_or_import_app_settings_with_home_sqlx(pool, None).await
}

pub async fn load_or_import_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<Value> {
    if let Some((schema_version, stored)) = crate::db::load_app_settings_sqlx(pool).await? {
        if schema_version > SETTINGS_SCHEMA_VERSION {
            return Err(InfraError::Validation(format!(
                "settings schema version {schema_version} is newer than supported version {SETTINGS_SCHEMA_VERSION}"
            )));
        }
        let settings = canonicalize_settings(stored)?;
        if schema_version < SETTINGS_SCHEMA_VERSION {
            crate::db::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &settings).await?;
        }
        return Ok(settings);
    }

    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let document = match read_settings_document(&paths.config_path) {
        Ok(doc) => doc,
        Err(err) => {
            tracing::warn!(
                "Failed to read legacy settings document from {:?}: {err}; falling back to default",
                paths.config_path
            );
            default_document()
        }
    };
    let imported = canonicalize_settings(document.settings)?;
    crate::db::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &imported).await?;
    Ok(imported)
}
