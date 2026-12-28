use crate::args::update::UpdateArgs;
use anyhow::{bail, Context, Result};
use asset_core::contracts::{
    cli_install_meta_path, parse_cli_install_metadata, serialize_cli_install_metadata,
    CliInstallMetadata, CliManagedBy, CLI_INSTALL_META_SCHEMA_VERSION,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use tempfile::NamedTempFile;

pub const DEFAULT_CLI_MANIFEST_URL: &str =
    "https://github.com/util6/assetiweave-releases/releases/latest/download/cli-manifest.json";
const INSTALL_LOCK_FILE: &str = ".aiwc-install.lock";
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const MANIFEST_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct UpdateRequest {
    pub check: bool,
    pub yes: bool,
    pub force: bool,
    pub manifest_url: Option<String>,
}

impl UpdateRequest {
    pub fn from_args(args: UpdateArgs) -> Self {
        Self {
            check: args.check,
            yes: args.yes,
            force: args.force,
            manifest_url: args.manifest_url,
        }
    }

    pub fn check_only(manifest_url: Option<String>) -> Self {
        Self {
            check: true,
            yes: false,
            force: false,
            manifest_url,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliReleaseManifest {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    pub targets: BTreeMap<String, CliTargetArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CliTargetArtifact {
    pub url: String,
    pub sha256: String,
    pub format: String,
}

#[derive(Debug, Clone)]
struct UpdateContext {
    current_version: String,
    target_triple: String,
    home_dir: Option<PathBuf>,
    target_exe: Option<PathBuf>,
}

pub async fn run_update(request: UpdateRequest) -> Result<Value> {
    let context = UpdateContext {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        target_triple: current_target_triple()?.to_string(),
        home_dir: asset_core::host::app_home_dir().ok(),
        target_exe: std::env::current_exe().ok(),
    };
    run_update_with_context(request, &context).await
}

async fn run_update_with_context(request: UpdateRequest, context: &UpdateContext) -> Result<Value> {
    let manifest_url = request
        .manifest_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CLI_MANIFEST_URL);

    let client = build_http_client(manifest_url)?;
    let manifest = fetch_manifest(&client, manifest_url).await?;
    validate_manifest(&manifest)?;

    let current_ver = semver::Version::parse(&context.current_version)
        .with_context(|| format!("invalid current CLI version '{}'", context.current_version))?;
    let latest_ver = semver::Version::parse(&manifest.version)
        .with_context(|| format!("invalid manifest version '{}'", manifest.version))?;

    let artifact = manifest
        .targets
        .get(&context.target_triple)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "release manifest {} does not include target '{}'",
                manifest.tag,
                context.target_triple
            )
        })?;
    validate_artifact(artifact)?;

    let existing_meta = context.home_dir.as_deref().and_then(read_metadata);
    let managed_by_desktop = is_desktop_managed_active(existing_meta.as_ref());
    let managed_by = effective_managed_by(managed_by_desktop);
    let release_url = format!(
        "https://github.com/util6/assetiweave-releases/releases/tag/{}",
        manifest.tag
    );

    if latest_ver <= current_ver {
        return Ok(json!({
            "checked": true,
            "update_available": false,
            "current": context.current_version,
            "latest": manifest.version,
            "target": context.target_triple,
            "action": "up_to_date",
            "managed_by": managed_by,
            "release_url": release_url,
            "message": format!("AssetIWeave CLI {} is up to date", context.current_version),
        }));
    }

    if request.check || !request.yes {
        let message = if managed_by_desktop {
            format!(
                "Update {} -> {} is available, but this aiwc is managed by AssetIWeave Desktop. Update via the desktop app or run `aiwc update --yes --force` to override.",
                context.current_version, manifest.version
            )
        } else {
            format!(
                "Update {} -> {} is available. Run `aiwc update --yes` to download, verify SHA256, and replace the binary.",
                context.current_version, manifest.version
            )
        };
        return Ok(json!({
            "checked": true,
            "update_available": true,
            "current": context.current_version,
            "latest": manifest.version,
            "target": context.target_triple,
            "action": "update_available",
            "managed_by": managed_by,
            "download_url": artifact.url,
            "sha256": artifact.sha256.to_ascii_lowercase(),
            "release_url": release_url,
            "message": message,
        }));
    }

    if managed_by_desktop && !request.force {
        let app_hint = existing_meta
            .as_ref()
            .and_then(|m| m.desktop_app_path.as_deref())
            .unwrap_or("AssetIWeave Desktop");
        bail!(
            "Refusing to self-update: this aiwc installation is managed by AssetIWeave Desktop ({app_hint}). \
             Update the desktop app to sync aiwc automatically, or re-run with `aiwc update --yes --force` to take over as standalone."
        );
    }

    let raw_exe = context
        .target_exe
        .as_deref()
        .context("failed to determine current aiwc executable path")?;
    let target_exe = fs::canonicalize(raw_exe)
        .with_context(|| format!("failed to resolve canonical path for {}", raw_exe.display()))?;
    let install_dir = target_exe
        .parent()
        .context("current aiwc executable has no parent directory")?
        .to_path_buf();

    let lock_path = install_dir.join(INSTALL_LOCK_FILE);
    let _lock = acquire_install_lock(&lock_path)?;

    let dl_client = build_http_client(&artifact.url)?;
    let (archive_temp, archive_sha) = download_and_hash(&dl_client, &artifact.url).await?;
    let expected_sha = artifact.sha256.to_ascii_lowercase();
    if archive_sha != expected_sha {
        bail!(
            "SHA256 mismatch for {}: expected {}, got {}",
            artifact.url,
            expected_sha,
            archive_sha
        );
    }

    let bin_name = expected_binary_name();
    let (staged_bin, binary_sha) = extract_binary_to_temp(
        archive_temp.path(),
        &artifact.format,
        &install_dir,
        bin_name,
    )?;
    replace_executable(staged_bin, &target_exe)?;

    if let Some(home_dir) = context.home_dir.as_deref() {
        let meta = CliInstallMetadata {
            schema_version: CLI_INSTALL_META_SCHEMA_VERSION,
            managed_by: CliManagedBy::Standalone,
            installed_version: manifest.version.clone(),
            installed_sha256: binary_sha.clone(),
            install_path: target_exe.to_string_lossy().to_string(),
            desktop_app_path: None,
            path_auto_configured_once: existing_meta
                .as_ref()
                .is_some_and(|m| m.path_auto_configured_once),
            updated_at: chrono::Utc::now().to_rfc3339(),
        };
        write_metadata_atomic(home_dir, &meta)?;
    }

    Ok(json!({
        "checked": true,
        "update_available": true,
        "current": context.current_version,
        "latest": manifest.version,
        "target": context.target_triple,
        "action": "updated",
        "managed_by": CliManagedBy::Standalone.as_str(),
        "installed_path": target_exe.to_string_lossy(),
        "sha256": binary_sha,
        "release_url": release_url,
        "message": format!(
            "Updated AssetIWeave CLI from {} to {} at {}",
            context.current_version,
            manifest.version,
            target_exe.display()
        ),
    }))
}

pub fn current_target_triple() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("windows", "x86_64") => Ok("x86_64-pc-windows-msvc"),
        (os, arch) => bail!("unsupported platform for aiwc self-update: {os}/{arch}"),
    }
}

fn expected_binary_name() -> &'static str {
    if cfg!(windows) {
        "aiwc.exe"
    } else {
        "aiwc"
    }
}

fn is_loopback_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    matches!(
        parsed.host_str(),
        Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
    )
}

fn build_http_client(target_url: &str) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .user_agent(format!("assetiweave-cli/{}", env!("CARGO_PKG_VERSION")));
    if is_loopback_url(target_url) {
        builder = builder.no_proxy();
    }
    builder.build().context("failed to build HTTP client")
}

async fn fetch_manifest(client: &reqwest::Client, url: &str) -> Result<CliReleaseManifest> {
    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to fetch CLI manifest from {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("failed to fetch CLI manifest from {url}: HTTP {status}");
    }
    let text = resp
        .text()
        .await
        .with_context(|| format!("failed to read CLI manifest body from {url}"))?;
    parse_manifest(&text)
}

fn parse_manifest(raw: &str) -> Result<CliReleaseManifest> {
    let manifest: CliReleaseManifest =
        serde_json::from_str(raw).context("failed to parse cli-manifest.json")?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn validate_manifest(manifest: &CliReleaseManifest) -> Result<()> {
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        bail!(
            "unsupported cli-manifest.json schema_version {} (expected {})",
            manifest.schema_version,
            MANIFEST_SCHEMA_VERSION
        );
    }
    semver::Version::parse(&manifest.version)
        .with_context(|| format!("invalid manifest semver version '{}'", manifest.version))?;
    if manifest.tag.trim().is_empty() {
        bail!("cli-manifest.json tag must not be empty");
    }
    Ok(())
}

fn validate_artifact(artifact: &CliTargetArtifact) -> Result<()> {
    if artifact.url.trim().is_empty() {
        bail!("cli-manifest.json artifact url must not be empty");
    }
    if artifact.sha256.len() != 64 || !artifact.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!(
            "cli-manifest.json artifact sha256 must be 64 hex characters, got '{}'",
            artifact.sha256
        );
    }
    if artifact.format != "tar.gz" && artifact.format != "zip" {
        bail!(
            "unsupported archive format '{}' in cli-manifest.json (expected 'tar.gz' or 'zip')",
            artifact.format
        );
    }
    Ok(())
}

fn is_desktop_managed_active(meta: Option<&CliInstallMetadata>) -> bool {
    let Some(meta) = meta else {
        return false;
    };
    if meta.managed_by != CliManagedBy::Desktop {
        return false;
    }
    meta.desktop_app_path
        .as_deref()
        .map(Path::new)
        .is_some_and(Path::exists)
}

fn effective_managed_by(desktop_active: bool) -> &'static str {
    if desktop_active {
        CliManagedBy::Desktop.as_str()
    } else {
        CliManagedBy::Standalone.as_str()
    }
}

fn read_metadata(home_dir: &Path) -> Option<CliInstallMetadata> {
    let path = cli_install_meta_path(home_dir);
    let raw = fs::read_to_string(path).ok()?;
    parse_cli_install_metadata(&raw).ok()
}

fn write_metadata_atomic(home_dir: &Path, meta: &CliInstallMetadata) -> Result<()> {
    fs::create_dir_all(home_dir)
        .with_context(|| format!("failed to create app home {}", home_dir.display()))?;
    let serialized =
        serialize_cli_install_metadata(meta).context("failed to serialize cli install metadata")?;
    let mut temp =
        NamedTempFile::new_in(home_dir).context("failed to create temp metadata file")?;
    temp.write_all(serialized.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .context("failed to write temp metadata file")?;
    let meta_path = cli_install_meta_path(home_dir);
    temp.persist(&meta_path)
        .with_context(|| format!("failed to persist metadata {}", meta_path.display()))?;
    Ok(())
}

fn acquire_install_lock(lock_path: &Path) -> Result<File> {
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .with_context(|| format!("failed to open install lock {}", lock_path.display()))?;
    lock_file
        .lock()
        .with_context(|| format!("failed to acquire install lock {}", lock_path.display()))?;
    Ok(lock_file)
}

async fn download_and_hash(client: &reqwest::Client, url: &str) -> Result<(NamedTempFile, String)> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to download CLI archive from {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("failed to download CLI archive from {url}: HTTP {status}");
    }
    let mut temp = NamedTempFile::new().context("failed to create temp archive file")?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;

    while let Some(chunk) = resp
        .chunk()
        .await
        .with_context(|| format!("failed reading response stream from {url}"))?
    {
        total = total.saturating_add(chunk.len() as u64);
        if total > MAX_ARCHIVE_BYTES {
            bail!("CLI archive exceeds maximum allowed size ({MAX_ARCHIVE_BYTES} bytes)");
        }
        hasher.update(&chunk);
        temp.write_all(&chunk)
            .context("failed writing downloaded archive chunk")?;
    }
    temp.as_file()
        .sync_all()
        .context("failed syncing downloaded archive")?;
    Ok((temp, format!("{:x}", hasher.finalize())))
}

fn normalize_safe_archive_path(raw: &str) -> Result<String> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
        bail!("unsafe archive entry path '{raw}'");
    }
    let mut parts = Vec::new();
    for component in Path::new(raw).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("non-UTF8 archive entry path '{raw}'"))?;
                parts.push(s);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("archive path traversal rejected: '{raw}'");
            }
        }
    }
    Ok(parts.join("/"))
}

fn extract_binary_to_temp(
    archive_path: &Path,
    format: &str,
    dest_dir: &Path,
    expected_name: &str,
) -> Result<(NamedTempFile, String)> {
    match format {
        "zip" => extract_zip_binary(archive_path, dest_dir, expected_name),
        "tar.gz" => extract_tar_gz_binary(archive_path, dest_dir, expected_name),
        other => bail!("unsupported archive format '{other}'"),
    }
}

fn copy_bounded_and_hash(
    reader: &mut dyn Read,
    dest_dir: &Path,
) -> Result<(NamedTempFile, String)> {
    let mut staged = NamedTempFile::new_in(dest_dir)
        .with_context(|| format!("failed to create staging file in {}", dest_dir.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        let n = reader
            .read(&mut buf)
            .context("failed reading extracted binary")?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_BINARY_BYTES {
            bail!("extracted binary exceeds maximum allowed size ({MAX_BINARY_BYTES} bytes)");
        }
        hasher.update(&buf[..n]);
        staged
            .write_all(&buf[..n])
            .context("failed writing staged binary")?;
    }
    staged
        .as_file()
        .sync_all()
        .context("failed syncing staged binary")?;
    Ok((staged, format!("{:x}", hasher.finalize())))
}

fn extract_zip_binary(
    archive_path: &Path,
    dest_dir: &Path,
    expected_name: &str,
) -> Result<(NamedTempFile, String)> {
    let file = File::open(archive_path).context("failed to open downloaded zip archive")?;
    let mut archive = zip::ZipArchive::new(file).context("failed to read zip archive")?;
    let mut extracted: Option<(NamedTempFile, String)> = None;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .with_context(|| format!("failed to inspect zip entry #{idx}"))?;
        let raw_name = entry
            .name()
            .with_context(|| format!("failed to decode zip entry #{idx} name"))?
            .to_string();
        let normalized = normalize_safe_archive_path(&raw_name)?;
        if let Some(mode) = entry.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                bail!("unsupported zip entry type (mode {mode:#o}) for '{raw_name}'");
            }
        }
        if entry.is_dir() {
            continue;
        }
        if normalized == expected_name {
            if extracted.is_some() {
                bail!("archive contains duplicate '{expected_name}' entries");
            }
            extracted = Some(copy_bounded_and_hash(&mut entry, dest_dir)?);
        }
    }

    extracted.ok_or_else(|| anyhow::anyhow!("zip archive does not contain '{expected_name}'"))
}

#[cfg(not(windows))]
fn extract_tar_gz_binary(
    archive_path: &Path,
    dest_dir: &Path,
    expected_name: &str,
) -> Result<(NamedTempFile, String)> {
    let file = File::open(archive_path).context("failed to open downloaded tar.gz archive")?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut extracted: Option<(NamedTempFile, String)> = None;

    for entry_res in archive.entries().context("failed to read tar.gz entries")? {
        let mut entry = entry_res.context("failed to inspect tar.gz entry")?;
        let raw_path = entry
            .path()
            .context("failed to decode tar entry path")?
            .to_string_lossy()
            .to_string();
        let normalized = normalize_safe_archive_path(&raw_path)?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            bail!("archive link entry rejected: '{raw_path}'");
        }
        if !entry_type.is_file() && !entry_type.is_dir() {
            bail!("unsupported tar entry type for '{raw_path}'");
        }
        if entry_type.is_dir() {
            continue;
        }
        if normalized == expected_name {
            if extracted.is_some() {
                bail!("archive contains duplicate '{expected_name}' entries");
            }
            extracted = Some(copy_bounded_and_hash(&mut entry, dest_dir)?);
        }
    }

    extracted.ok_or_else(|| anyhow::anyhow!("tar.gz archive does not contain '{expected_name}'"))
}

#[cfg(windows)]
fn extract_tar_gz_binary(
    _archive_path: &Path,
    _dest_dir: &Path,
    _expected_name: &str,
) -> Result<(NamedTempFile, String)> {
    bail!("tar.gz archives are not supported on Windows self-update (expected 'zip')")
}

#[cfg(unix)]
fn replace_executable(staged: NamedTempFile, target: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o755))
        .context("failed to mark updated aiwc executable")?;
    staged
        .as_file()
        .sync_all()
        .context("failed to sync updated aiwc binary")?;
    staged
        .persist(target)
        .map_err(|err| io::Error::other(err.to_string()))
        .with_context(|| format!("failed to replace executable {}", target.display()))?;
    Ok(())
}

#[cfg(windows)]
fn replace_executable(staged: NamedTempFile, target: &Path) -> Result<()> {
    let old_path = target.with_file_name(format!(
        "{}.old",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("aiwc.exe")
    ));
    let _ = fs::remove_file(&old_path);
    let moved_old = if target.exists() {
        fs::rename(target, &old_path).with_context(|| {
            format!("failed to stage existing binary at {}", old_path.display())
        })?;
        true
    } else {
        false
    };
    if let Err(err) = staged.persist(target) {
        if moved_old {
            let _ = fs::rename(&old_path, target);
        }
        return Err(io::Error::other(err.to_string()))
            .with_context(|| format!("failed to replace executable {}", target.display()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "self_update_tests.rs"]
mod tests;
