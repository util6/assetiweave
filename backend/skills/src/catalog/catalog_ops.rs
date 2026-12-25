use sqlx::SqlitePool;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

use crate::catalog::{
    Asset, AssetKind, CatalogAsset, SkillBackupAssetStatus, SkillBackupSettings, SkillBackupState,
    Source, SourceKind, SourceOrigin, SourceScannerKind,
};
use crate::scanner::skill_paths::{
    default_skill_backup_root, default_skill_backup_root_at, git_browser_url,
    git_repository_for_path,
};
use asset_core::contracts::{AppError, AppResult};
use asset_core::host::filesystem::same_path_or_text;
use asset_core::host::path_utils::{
    display_path, expand_path, find_git_root, normalize_path_for_storage,
};

pub const SKILL_BACKUP_SOURCE_ID: &str = "assetiweave-library-skills";

pub fn is_os_temp_dir_path(raw_path: &str) -> bool {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let normalized = trimmed.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    if normalized == "/tmp"
        || normalized.starts_with("/tmp/")
        || normalized == "/private/tmp"
        || normalized.starts_with("/private/tmp/")
        || normalized.starts_with("/var/folders/")
        || lower.contains("/appdata/local/temp/")
        || lower.ends_with("/appdata/local/temp")
    {
        return true;
    }
    let system_temp = std::env::temp_dir();
    let candidate = expand_path(trimmed).unwrap_or_else(|_| PathBuf::from(trimmed));
    asset_core::host::host_filesystem::HostFilesystem::current().is_within(&candidate, &system_temp)
}

pub fn validate_library_backup_root(db_path: &Path, next_root: &Path) -> AppResult<()> {
    if !is_os_temp_dir_path(&db_path.to_string_lossy())
        && is_os_temp_dir_path(&next_root.to_string_lossy())
    {
        return Err(AppError::Validation(
            "skill backup root cannot be placed inside an OS temporary directory".to_string(),
        ));
    }
    Ok(())
}

#[allow(dead_code)]
pub fn assetiweave_library_source() -> Source {
    assetiweave_library_source_at(None)
}

pub fn assetiweave_library_source_at(explicit_home: Option<&Path>) -> Source {
    let default_root = match explicit_home {
        Some(home) => Ok(default_skill_backup_root_at(home)),
        None => default_skill_backup_root(),
    };
    let root_path = default_root
        .and_then(|path| normalize_path_for_storage(&path.to_string_lossy()))
        .unwrap_or_else(|_| "~/.assetiweave/skills".to_string());
    assetiweave_library_source_with_root(root_path)
}

pub fn assetiweave_library_source_with_root(root_path: String) -> Source {
    Source {
        id: SKILL_BACKUP_SOURCE_ID.to_string(),
        name: "AssetIWeave Skill Backup Library".to_string(),
        kind: SourceKind::Local,
        root_path,
        scanner_kind: SourceScannerKind::Skill,
        source_origin: SourceOrigin::AssetiweaveLibrary,
        repo_root: None,
        scan_root: String::new(),
        git_remote_url: None,
        git_branch: None,
        git_commit_sha: None,
        git_last_fetched_at: None,
        git_sync_status: None,
        origin_app_kind: None,
        origin_provider_id: None,
        include_globs: vec!["**/SKILL.md".to_string()],
        exclude_globs: vec![
            "**/.git/**".to_string(),
            "**/.system/**".to_string(),
            "**/node_modules/**".to_string(),
            "**/target/**".to_string(),
            "**/dist/**".to_string(),
        ],
        default_kind: Some(AssetKind::Skill),
        enabled: true,
        priority: -100,
        last_scanned_at: None,
        last_scan_status: Some("pending".to_string()),
    }
}

pub async fn skill_backup_root_sqlx(pool: &SqlitePool) -> AppResult<PathBuf> {
    skill_backup_root_with_home_sqlx(pool, None).await
}

pub async fn skill_backup_root_with_home_sqlx(
    pool: &SqlitePool,
    explicit_home: Option<&Path>,
) -> AppResult<PathBuf> {
    let root = skill_backup_root_with_home_readonly_sqlx(pool, explicit_home).await?;
    fs::create_dir_all(&root).map_err(AppError::external)?;
    Ok(root)
}

pub async fn skill_backup_root_with_home_readonly_sqlx(
    pool: &SqlitePool,
    explicit_home: Option<&Path>,
) -> AppResult<PathBuf> {
    let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
    let root_path = skill_backup_root_path(sources, explicit_home);
    Ok(expand_path(&root_path)?)
}

#[allow(dead_code)]
pub async fn skill_backup_settings_sqlx(pool: &SqlitePool) -> AppResult<SkillBackupSettings> {
    skill_backup_settings_with_home_sqlx(pool, None).await
}

pub async fn skill_backup_settings_with_home_sqlx(
    pool: &SqlitePool,
    explicit_home: Option<&Path>,
) -> AppResult<SkillBackupSettings> {
    let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
    build_skill_backup_settings(sources, explicit_home)
}

fn skill_backup_root_path(sources: Vec<Source>, explicit_home: Option<&Path>) -> String {
    sources
        .into_iter()
        .find(|source| source.id == SKILL_BACKUP_SOURCE_ID)
        .map(|source| source.root_path)
        .unwrap_or_else(|| {
            let default_root = match explicit_home {
                Some(home) => Ok(default_skill_backup_root_at(home)),
                None => default_skill_backup_root(),
            };
            default_root
                .and_then(|path| normalize_path_for_storage(&path.to_string_lossy()))
                .unwrap_or_else(|_| "~/.assetiweave/skills".to_string())
        })
}

fn build_skill_backup_settings(
    sources: Vec<Source>,
    explicit_home: Option<&Path>,
) -> AppResult<SkillBackupSettings> {
    let default_root = match explicit_home {
        Some(home) => default_skill_backup_root_at(home),
        None => default_skill_backup_root()?,
    };
    let source = sources
        .into_iter()
        .find(|source| source.id == SKILL_BACKUP_SOURCE_ID)
        .unwrap_or_else(|| assetiweave_library_source_at(explicit_home));
    let expanded_root = expand_path(&source.root_path)?;
    let default_root_path = normalize_path_for_storage(&default_root.to_string_lossy())?;
    Ok(SkillBackupSettings {
        display_root_path: display_path(&source.root_path)?,
        display_default_root_path: display_path(&default_root_path)?,
        root_path: source.root_path,
        expanded_root_path: expanded_root.to_string_lossy().to_string(),
        default_root_path,
        is_default_root: same_path_or_text(&expanded_root, &default_root),
        exists: expanded_root.exists(),
    })
}

pub async fn catalog_assets_sqlx(
    pool: &SqlitePool,
    kind: Option<AssetKind>,
) -> AppResult<Vec<CatalogAsset>> {
    let assets = crate::catalog::asset_repo::load_assets_sqlx(pool, kind).await?;
    let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
    let assets = filter_unavailable_backup_library_assets(assets, &sources);
    Ok(build_catalog_assets(assets, &sources))
}

pub async fn source_assets_sqlx(
    pool: &SqlitePool,
    kind: Option<AssetKind>,
) -> AppResult<Vec<CatalogAsset>> {
    let assets = crate::catalog::asset_repo::load_assets_sqlx(pool, kind).await?;
    let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
    let assets = filter_unavailable_backup_library_assets(assets, &sources);
    Ok(build_source_assets(assets, &sources))
}

pub async fn catalog_visible_assets_sqlx(
    pool: &SqlitePool,
    kind: Option<AssetKind>,
) -> AppResult<Vec<Asset>> {
    let assets = crate::catalog::asset_repo::load_assets_sqlx(pool, kind).await?;
    let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
    let assets = filter_unavailable_backup_library_assets(assets, &sources);
    Ok(build_catalog_asset_entries(assets, &sources)
        .into_iter()
        .map(|catalog_asset| catalog_asset.asset)
        .collect())
}

fn filter_unavailable_backup_library_assets(assets: Vec<Asset>, sources: &[Source]) -> Vec<Asset> {
    let source_by_id = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect::<HashMap<_, _>>();
    assets
        .into_iter()
        .filter(|asset| {
            let source = source_by_id.get(asset.source_id.as_str()).copied();
            !unavailable_backup_library_asset(asset, source)
        })
        .collect()
}

pub fn build_catalog_assets(assets: Vec<Asset>, sources: &[Source]) -> Vec<CatalogAsset> {
    let mut catalog_assets = build_catalog_asset_entries(assets, sources);
    attach_git_repository_info(&mut catalog_assets);
    catalog_assets
}

pub fn build_source_assets(assets: Vec<Asset>, sources: &[Source]) -> Vec<CatalogAsset> {
    let source_by_id = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect::<HashMap<_, _>>();
    let mut catalog_assets = assets
        .into_iter()
        .map(|asset| {
            let backup_status = standalone_backup_status(
                &asset,
                source_by_id.get(asset.source_id.as_str()).copied(),
            );
            catalog_asset(asset, backup_status)
        })
        .collect::<Vec<_>>();
    attach_git_repository_info(&mut catalog_assets);
    catalog_assets.sort_by(|left, right| {
        left.asset
            .source_id
            .cmp(&right.asset.source_id)
            .then_with(|| left.asset.name.cmp(&right.asset.name))
            .then_with(|| left.asset.relative_path.cmp(&right.asset.relative_path))
    });
    catalog_assets
}

fn build_catalog_asset_entries(assets: Vec<Asset>, sources: &[Source]) -> Vec<CatalogAsset> {
    let source_by_id = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect::<HashMap<_, _>>();
    let mut content_groups: BTreeMap<String, Vec<Asset>> = BTreeMap::new();
    let mut without_identity = Vec::new();

    for asset in assets {
        let source = source_by_id.get(asset.source_id.as_str()).copied();
        if asset.kind == AssetKind::Skill {
            if let Some(content_hash) = asset.content_hash.clone().filter(|hash| !hash.is_empty()) {
                content_groups.entry(content_hash).or_default().push(asset);
                continue;
            }
        }
        let backup_status = standalone_backup_status(&asset, source);
        without_identity.push(catalog_asset(asset, backup_status));
    }

    let mut catalog_assets = without_identity;
    for mut group in content_groups.into_values() {
        if group.len() == 1 {
            let asset = group.remove(0);
            let backup_status = standalone_backup_status(
                &asset,
                source_by_id.get(asset.source_id.as_str()).copied(),
            );
            catalog_assets.push(catalog_asset(asset, backup_status));
            continue;
        }

        group.sort_by(|left, right| {
            let left_score =
                canonical_asset_score(left, source_by_id.get(left.source_id.as_str()).copied());
            let right_score =
                canonical_asset_score(right, source_by_id.get(right.source_id.as_str()).copied());
            left_score
                .cmp(&right_score)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.stored_path.cmp(&right.stored_path))
        });

        let canonical = group.remove(0);
        let hidden_asset_ids = group
            .iter()
            .map(|asset| asset.id.clone())
            .collect::<Vec<_>>();
        let backup_path = std::iter::once(&canonical)
            .chain(group.iter())
            .find(|asset| {
                backup_entry_state(asset, source_by_id.get(asset.source_id.as_str()).copied())
                    == Some(SkillBackupState::BackedUp)
            })
            .map(|asset| asset.stored_path.clone());
        let backup_status = if let Some(backup_path) = backup_path {
            Some(SkillBackupAssetStatus {
                state: SkillBackupState::BackedUp,
                display_backup_path: display_path(&backup_path).ok(),
                backup_path: Some(backup_path),
                hidden_asset_ids: hidden_asset_ids.clone(),
            })
        } else {
            standalone_backup_status(
                &canonical,
                source_by_id.get(canonical.source_id.as_str()).copied(),
            )
            .map(|mut status| {
                status.hidden_asset_ids = hidden_asset_ids.clone();
                status
            })
        };

        let mut entry = catalog_asset(canonical, backup_status);
        entry.hidden_asset_ids = hidden_asset_ids;
        catalog_assets.push(entry);
    }

    catalog_assets.sort_by(|left, right| {
        left.asset
            .name
            .cmp(&right.asset.name)
            .then_with(|| left.asset.relative_path.cmp(&right.asset.relative_path))
    });
    catalog_assets
}

fn attach_git_repository_info(catalog_assets: &mut [CatalogAsset]) {
    let mut repository_by_root = HashMap::new();
    for catalog_asset in catalog_assets {
        let Some(asset_path) = expand_path(&catalog_asset.asset.stored_path).ok() else {
            continue;
        };
        let asset_path = asset_path.as_path();
        let Some(repository_root) = find_git_root(asset_path) else {
            continue;
        };
        let repository = repository_by_root
            .entry(repository_root.clone())
            .or_insert_with(|| git_repository_for_path(&repository_root));
        catalog_asset.repository = repository.clone().map(|mut repository| {
            repository.web_url = repository
                .remote_url
                .as_deref()
                .and_then(|remote| git_browser_url(remote, &repository_root, asset_path));
            repository
        });
    }
}

fn catalog_asset(asset: Asset, backup_status: Option<SkillBackupAssetStatus>) -> CatalogAsset {
    let display_path =
        display_path(&asset.stored_path).unwrap_or_else(|_| asset.stored_path.clone());
    CatalogAsset {
        asset,
        display_path,
        repository: None,
        backup_status,
        hidden_asset_ids: Vec::new(),
    }
}

fn standalone_backup_status(
    asset: &Asset,
    source: Option<&Source>,
) -> Option<SkillBackupAssetStatus> {
    backup_entry_state(asset, source).map(|state| SkillBackupAssetStatus {
        state,
        display_backup_path: display_path(&asset.stored_path).ok(),
        backup_path: Some(asset.stored_path.clone()),
        hidden_asset_ids: Vec::new(),
    })
}

fn unavailable_backup_library_asset(asset: &Asset, source: Option<&Source>) -> bool {
    if asset.kind != AssetKind::Skill || backup_entry_state(asset, source).is_none() {
        return false;
    }

    let Ok(asset_path) = expand_path(&asset.stored_path) else {
        return true;
    };
    if !asset_path.exists() {
        return true;
    }

    source
        .and_then(|source| expand_path(&source.root_path).ok())
        .is_some_and(|root| !path_is_inside_or_same(&root, &asset_path))
}

fn path_is_inside_or_same(root: &Path, path: &Path) -> bool {
    asset_core::host::host_filesystem::HostFilesystem::current().is_within(path, root)
}

fn backup_entry_state(asset: &Asset, source: Option<&Source>) -> Option<SkillBackupState> {
    let source = source?;
    if source.id != SKILL_BACKUP_SOURCE_ID
        && !matches!(source.source_origin, SourceOrigin::AssetiweaveLibrary)
    {
        return None;
    }

    if asset.relative_path.starts_with("downloaded/")
        || asset.relative_path.starts_with("imported/")
    {
        return Some(SkillBackupState::Downloaded);
    }
    if asset.relative_path.starts_with("backed-up/") {
        return Some(SkillBackupState::BackedUp);
    }
    None
}

fn canonical_asset_score(asset: &Asset, source: Option<&Source>) -> u8 {
    let Some(source) = source else {
        return 50;
    };
    match source.source_origin {
        SourceOrigin::AssetiweaveSystem => 0,
        SourceOrigin::AppTarget | SourceOrigin::AppLocal => 50,
        SourceOrigin::AssetiweaveLibrary => match backup_entry_state(asset, Some(source)) {
            Some(SkillBackupState::Downloaded) => 30,
            Some(SkillBackupState::BackedUp) => 40,
            None => 35,
        },
        SourceOrigin::GitRepo | SourceOrigin::LocalFolder | SourceOrigin::Custom => 10,
    }
}

#[cfg(test)]
#[path = "catalog_ops_tests.rs"]
mod tests;
