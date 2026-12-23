use crate::catalog::{Asset, AssetKind, SkillRemoteSource, Source};
use chrono::Utc;
use std::fs;
use uuid::Uuid;

use crate::catalog::{
    GitSyncStatus, RehydrateMode, RehydrateParams, RehydrateResult, RehydrateSourceOutcome,
    RehydrateUpstreamOutcome, SourceOrigin,
};
use crate::scanner::skill_paths::{inspect_git_repo_metadata, resolve_asset_path};
use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult};
use asset_core::host::host_process::{
    run_host_command_async, HostCommandSpec, HostInput, HostProcessError,
};
use asset_core::host::path_utils::expand_path;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

impl SkillsService {
    /// Rehydrate missing local `git_repo` sources and loose `skill_upstreams`
    /// downloads from their recorded upstream remotes, then rescan affected
    /// sources with zero `skills.id` drift and reconcile all enabled targets.
    pub async fn rehydrate_skills(&self, params: RehydrateParams) -> AppResult<RehydrateResult> {
        let pool = self.kernel.pool();
        let all_sources = self.list_sources().await?;

        let selected_git_sources: Vec<Source> = if let Some(source_id) = params
            .source_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            let matched = all_sources
                .iter()
                .find(|source| source.id == source_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound(format!("source not found: {source_id}")))?;
            if matched.source_origin == SourceOrigin::AssetiweaveLibrary {
                Vec::new()
            } else {
                vec![matched]
            }
        } else {
            all_sources
                .iter()
                .filter(|source| source.source_origin == SourceOrigin::GitRepo)
                .cloned()
                .collect()
        };

        let mut source_outcomes = Vec::with_capacity(selected_git_sources.len());
        let mut sources_to_rescan: Vec<Source> = Vec::new();

        for mut source in selected_git_sources {
            let was_missing = source.git_sync_status == Some(GitSyncStatus::MissingLocal);
            let outcome =
                rehydrate_single_git_source(&mut source, params.mode, params.dry_run).await;
            if outcome.action == "cloned" {
                crate::catalog::source_repo::upsert_source_sqlx(pool, &source).await?;
                sources_to_rescan.push(source);
            } else if outcome.action == "already_present" && was_missing && !params.dry_run {
                sources_to_rescan.push(source);
            }
            source_outcomes.push(outcome);
        }

        let include_upstreams = params
            .source_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .is_none_or(|id| id == "assetiweave-library-skills");

        let mut upstream_outcomes = Vec::new();
        let mut reacquired_library = false;
        if include_upstreams {
            let upstreams =
                crate::catalog::skill_remote_repo::list_skill_remote_sources_sqlx(pool).await?;
            let all_assets =
                crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
            let asset_by_id: HashMap<String, Asset> = all_assets
                .into_iter()
                .map(|asset| (asset.id.clone(), asset))
                .collect();
            let backup_root = if params.dry_run {
                super::catalog_ops::skill_backup_root_with_home_readonly_sqlx(
                    pool,
                    Some(self.kernel.config().home_dir.as_path()),
                )
                .await?
            } else {
                super::catalog_ops::skill_backup_root_with_home_sqlx(
                    pool,
                    Some(self.kernel.config().home_dir.as_path()),
                )
                .await?
            };

            for upstream in upstreams {
                let Some(asset) = asset_by_id.get(&upstream.asset_id) else {
                    continue;
                };
                let outcome =
                    rehydrate_single_upstream(&upstream, asset, &backup_root, params.dry_run).await;
                if outcome.action == "reacquired" {
                    reacquired_library = true;
                }
                upstream_outcomes.push(outcome);
            }
        }

        if reacquired_library {
            if let Some(lib_source) = all_sources
                .into_iter()
                .find(|source| source.id == "assetiweave-library-skills")
            {
                if !sources_to_rescan
                    .iter()
                    .any(|existing| existing.id == lib_source.id)
                {
                    sources_to_rescan.push(lib_source);
                }
            }
        }

        let mut rescanned_skill_count = 0usize;
        if !params.dry_run && !sources_to_rescan.is_empty() {
            let rescan_ids: HashSet<String> = sources_to_rescan
                .iter()
                .map(|source| source.id.clone())
                .collect();
            let all_after = super::source_scanner::scan_selected_sources(
                pool,
                sources_to_rescan,
                super::source_scanner::scan_skill_source,
            )
            .await?;
            rescanned_skill_count = all_after
                .iter()
                .filter(|asset| rescan_ids.contains(&asset.source_id))
                .count();
        }

        let reconcile_results = if !params.dry_run && params.reconcile {
            self.reconcile_all_targets(false).await?
        } else {
            Vec::new()
        };

        Ok(RehydrateResult {
            dry_run: params.dry_run,
            mode: params.mode,
            sources: source_outcomes,
            upstreams: upstream_outcomes,
            rescanned_skill_count,
            reconcile_results,
        })
    }
}

async fn rehydrate_single_git_source(
    source: &mut Source,
    mode: RehydrateMode,
    dry_run: bool,
) -> RehydrateSourceOutcome {
    let scan_dir = match expand_path(&source.root_path) {
        Ok(path) => path,
        Err(error) => {
            return RehydrateSourceOutcome {
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                root_path: source.root_path.clone(),
                repo_root: source.repo_root.clone(),
                remote_url: source.git_remote_url.clone(),
                action: "failed".to_string(),
                checked_out_sha: None,
                error: Some(error.to_string()),
            };
        }
    };
    let clone_target = match resolve_git_clone_target(source, &scan_dir) {
        Ok(path) => path,
        Err(error) => {
            return RehydrateSourceOutcome {
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                root_path: source.root_path.clone(),
                repo_root: source.repo_root.clone(),
                remote_url: source.git_remote_url.clone(),
                action: "failed".to_string(),
                checked_out_sha: None,
                error: Some(error.to_string()),
            };
        }
    };

    if scan_dir.exists() && clone_target.join(".git").exists() {
        return RehydrateSourceOutcome {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            root_path: source.root_path.clone(),
            repo_root: source.repo_root.clone(),
            remote_url: source.git_remote_url.clone(),
            action: "already_present".to_string(),
            checked_out_sha: source.git_commit_sha.clone(),
            error: None,
        };
    }

    let Some(remote_url) = source
        .git_remote_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string)
    else {
        return RehydrateSourceOutcome {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            root_path: source.root_path.clone(),
            repo_root: source.repo_root.clone(),
            remote_url: None,
            action: "skipped_no_remote".to_string(),
            checked_out_sha: None,
            error: None,
        };
    };

    if dry_run {
        return RehydrateSourceOutcome {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            root_path: source.root_path.clone(),
            repo_root: source.repo_root.clone(),
            remote_url: Some(remote_url),
            action: "would_clone".to_string(),
            checked_out_sha: source.git_commit_sha.clone(),
            error: None,
        };
    }

    if let Err(error) = clone_git_source_repo(
        &remote_url,
        &clone_target,
        mode,
        source.git_branch.as_deref(),
        source.git_commit_sha.as_deref(),
    )
    .await
    {
        return RehydrateSourceOutcome {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            root_path: source.root_path.clone(),
            repo_root: source.repo_root.clone(),
            remote_url: Some(remote_url),
            action: "failed".to_string(),
            checked_out_sha: None,
            error: Some(error.to_string()),
        };
    }

    if !scan_dir.exists() {
        return RehydrateSourceOutcome {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            root_path: source.root_path.clone(),
            repo_root: source.repo_root.clone(),
            remote_url: Some(remote_url),
            action: "failed".to_string(),
            checked_out_sha: None,
            error: Some(format!(
                "cloned repository does not contain configured subpath: {}",
                scan_dir.display()
            )),
        };
    }

    let preserved_branch = source.git_branch.clone();
    super::sources::populate_git_metadata_for_source(source);
    if matches!(mode, RehydrateMode::CommitSha) && source.git_branch.is_none() {
        source.git_branch = preserved_branch;
    }
    let now = Utc::now().to_rfc3339();
    source.git_last_fetched_at = Some(now.clone());
    if source.git_sync_status.is_none()
        || source.git_sync_status == Some(GitSyncStatus::MissingLocal)
    {
        source.git_sync_status = Some(GitSyncStatus::Clean);
    }
    let checked_out_sha = inspect_git_repo_metadata(&clone_target)
        .and_then(|meta| meta.commit_sha)
        .or_else(|| source.git_commit_sha.clone());

    RehydrateSourceOutcome {
        source_id: source.id.clone(),
        source_name: source.name.clone(),
        root_path: source.root_path.clone(),
        repo_root: source.repo_root.clone(),
        remote_url: Some(remote_url),
        action: "cloned".to_string(),
        checked_out_sha,
        error: None,
    }
}

fn resolve_git_clone_target(source: &Source, scan_dir: &Path) -> AppResult<PathBuf> {
    if let Some(repo_root) = source
        .repo_root
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(expand_path(repo_root)?);
    }
    let subpath = source.scan_root.trim().trim_matches('/');
    if subpath.is_empty() {
        return Ok(scan_dir.to_path_buf());
    }
    let mut target = scan_dir.to_path_buf();
    for segment in subpath.split('/').rev() {
        if segment.is_empty() || segment == "." {
            continue;
        }
        let matches = target
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == segment);
        if matches {
            target.pop();
        } else {
            return Ok(scan_dir.to_path_buf());
        }
    }
    Ok(target)
}

async fn clone_git_source_repo(
    remote_url: &str,
    clone_target: &Path,
    mode: RehydrateMode,
    branch: Option<&str>,
    commit_sha: Option<&str>,
) -> AppResult<()> {
    if clone_target.exists() {
        if clone_target.join(".git").exists() {
            return Ok(());
        }
        let is_empty = fs::read_dir(clone_target)
            .map_err(|error| AppError::Storage(error.to_string()))?
            .next()
            .is_none();
        if is_empty {
            fs::remove_dir(clone_target).map_err(|error| AppError::Storage(error.to_string()))?;
        } else {
            return Err(AppError::Conflict(format!(
                "rehydrate destination already exists and is not empty: {}",
                clone_target.display()
            )));
        }
    }
    if let Some(parent) = clone_target.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::Storage(error.to_string()))?;
    }

    match mode {
        RehydrateMode::Branch => {
            if let Some(branch_name) = branch.map(str::trim).filter(|b| !b.is_empty()) {
                let args = vec![
                    "clone".to_string(),
                    "--branch".to_string(),
                    branch_name.to_string(),
                    remote_url.to_string(),
                    clone_target.to_string_lossy().to_string(),
                ];
                if run_git_command(args, None).await.is_ok() {
                    return Ok(());
                }
                let _ = fs::remove_dir_all(clone_target);
            }
            let args = vec![
                "clone".to_string(),
                remote_url.to_string(),
                clone_target.to_string_lossy().to_string(),
            ];
            run_git_command(args, None).await
        }
        RehydrateMode::CommitSha => {
            let clone_args = vec![
                "clone".to_string(),
                remote_url.to_string(),
                clone_target.to_string_lossy().to_string(),
            ];
            run_git_command(clone_args, None).await?;
            if let Some(sha) = commit_sha.map(str::trim).filter(|s| !s.is_empty()) {
                let checkout_args = vec![
                    "-C".to_string(),
                    clone_target.to_string_lossy().to_string(),
                    "checkout".to_string(),
                    "--detach".to_string(),
                    sha.to_string(),
                ];
                run_git_command(checkout_args, None).await?;
            }
            Ok(())
        }
    }
}

async fn rehydrate_single_upstream(
    upstream: &SkillRemoteSource,
    asset: &Asset,
    backup_root: &Path,
    dry_run: bool,
) -> RehydrateUpstreamOutcome {
    let skill_dir = match resolve_asset_path(asset) {
        Ok(path) => path,
        Err(error) => {
            return RehydrateUpstreamOutcome {
                skill_id: upstream.asset_id.clone(),
                repo_url: upstream.repo_url.clone(),
                branch: upstream.branch.clone(),
                subpath: upstream.path.clone(),
                action: "failed".to_string(),
                error: Some(error.to_string()),
            };
        }
    };

    if skill_dir.join("SKILL.md").is_file() {
        return RehydrateUpstreamOutcome {
            skill_id: upstream.asset_id.clone(),
            repo_url: upstream.repo_url.clone(),
            branch: upstream.branch.clone(),
            subpath: upstream.path.clone(),
            action: "already_present".to_string(),
            error: None,
        };
    }

    if dry_run {
        return RehydrateUpstreamOutcome {
            skill_id: upstream.asset_id.clone(),
            repo_url: upstream.repo_url.clone(),
            branch: upstream.branch.clone(),
            subpath: upstream.path.clone(),
            action: "would_reacquire".to_string(),
            error: None,
        };
    }

    let staging_dir = backup_root
        .join(".staging")
        .join(format!("rehydrate-{}", &Uuid::new_v4().to_string()[..8]));
    let clone_res = clone_upstream_to_dir(upstream, &staging_dir, &skill_dir).await;
    let _ = fs::remove_dir_all(&staging_dir);

    match clone_res {
        Ok(()) => RehydrateUpstreamOutcome {
            skill_id: upstream.asset_id.clone(),
            repo_url: upstream.repo_url.clone(),
            branch: upstream.branch.clone(),
            subpath: upstream.path.clone(),
            action: "reacquired".to_string(),
            error: None,
        },
        Err(error) => RehydrateUpstreamOutcome {
            skill_id: upstream.asset_id.clone(),
            repo_url: upstream.repo_url.clone(),
            branch: upstream.branch.clone(),
            subpath: upstream.path.clone(),
            action: "failed".to_string(),
            error: Some(error.to_string()),
        },
    }
}

async fn clone_upstream_to_dir(
    upstream: &SkillRemoteSource,
    staging_dir: &Path,
    skill_dir: &Path,
) -> AppResult<()> {
    if let Some(parent) = staging_dir.parent() {
        fs::create_dir_all(parent).map_err(|error| AppError::Storage(error.to_string()))?;
    }
    let mut args = vec!["clone".to_string(), "--depth".to_string(), "1".to_string()];
    let branch = upstream.branch.trim();
    if !branch.is_empty() && branch != "HEAD" {
        args.extend(["--branch".to_string(), branch.to_string()]);
    }
    args.extend([
        upstream.repo_url.clone(),
        staging_dir.to_string_lossy().to_string(),
    ]);
    run_git_command(args, None).await?;
    let source_skill_dir =
        super::skill_remote::resolve_cloned_skill_dir(staging_dir, upstream.path.as_deref())?;
    if skill_dir.exists() && !skill_dir.join("SKILL.md").is_file() {
        let is_empty = fs::read_dir(skill_dir)
            .map_err(|error| AppError::Storage(error.to_string()))?
            .next()
            .is_none();
        if is_empty {
            let _ = fs::remove_dir(skill_dir);
        }
    }
    asset_core::host::filesystem::copy_dir(&source_skill_dir, skill_dir).map_err(AppError::external)
}

async fn run_git_command(args: Vec<String>, working_dir: Option<PathBuf>) -> AppResult<()> {
    let spec = HostCommandSpec {
        program: PathBuf::from("git"),
        args,
        env: vec![("GIT_TERMINAL_PROMPT".to_string(), "0".to_string())],
        working_dir,
        stdin: HostInput::Null,
        timeout: Duration::from_secs(120),
        stdout_limit: 1024 * 1024,
        stderr_limit: 256 * 1024,
    };
    let output = run_host_command_async(spec, None)
        .await
        .map_err(|error| match error {
            HostProcessError::Cancelled => {
                AppError::Cancelled("git operation cancelled".to_string())
            }
            other => AppError::Process(format!("failed to execute git: {other:?}")),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Process(format!("git command failed: {stderr}")));
    }
    Ok(())
}

#[cfg(test)]
#[path = "rehydrate_tests.rs"]
mod tests;
