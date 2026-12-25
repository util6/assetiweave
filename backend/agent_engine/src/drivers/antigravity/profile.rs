//! Private `GEMINI_HOME` profile preparation for one Antigravity account.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use agent_contracts::ProviderError;

use super::{
    config::{AntigravityAuthConfig, AntigravityAuthMethod},
    platform::AntigravityPlatform,
    storage::AntigravityInstanceDirectories,
};

/// Prepared runtime view of an instance's isolated profile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityProfile {
    pub gemini_home: PathBuf,
    pub acp_directory: PathBuf,
    pub token_path: PathBuf,
    pub cli_token_path: PathBuf,
    pub temp_directory: PathBuf,
    pub settings_path: PathBuf,
}

impl AntigravityProfile {
    /// Builds the profile view for already-resolved instance directories.
    pub fn from_directories(directories: &AntigravityInstanceDirectories) -> Self {
        Self {
            gemini_home: directories.profile.clone(),
            acp_directory: directories.acp_directory(),
            token_path: directories.token_path(),
            cli_token_path: directories.cli_token_path(),
            temp_directory: directories.runtime_temp.clone(),
            settings_path: directories.settings_path(),
        }
    }
}

fn profile_error(message: impl Into<String>) -> ProviderError {
    ProviderError::Other {
        message: message.into(),
        retryable: false,
    }
}

/// Rejects app-owned paths that a previous process replaced with a link.
fn ensure_private_directory(path: &Path) -> Result<(), ProviderError> {
    fs::create_dir_all(path).map_err(|error| {
        profile_error(format!(
            "could not create the Antigravity profile directory {}: {error}",
            path.display()
        ))
    })?;
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        profile_error(format!(
            "could not inspect the Antigravity profile directory {}: {error}",
            path.display()
        ))
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(profile_error(format!(
            "the Antigravity profile directory {} is not a real directory",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| {
            profile_error(format!(
                "could not restrict the Antigravity profile directory {}: {error}",
                path.display()
            ))
        })?;
    }
    Ok(())
}

fn write_private_file(path: &Path, contents: &str) -> Result<(), ProviderError> {
    if fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(profile_error(format!(
            "refusing to overwrite the linked Antigravity profile file {}",
            path.display()
        )));
    }
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "profile".to_string());
    let temp_path = path.with_file_name(format!("{stem}.{}.tmp", uuid::Uuid::new_v4()));
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&temp_path).map_err(|error| {
            profile_error(format!(
                "could not write the Antigravity profile settings {}: {error}",
                path.display()
            ))
        })?;
        file.write_all(contents.as_bytes()).map_err(|error| {
            profile_error(format!(
                "could not write the Antigravity profile settings {}: {error}",
                path.display()
            ))
        })?;
        file.sync_all().map_err(|error| {
            profile_error(format!(
                "could not flush the Antigravity profile settings {}: {error}",
                path.display()
            ))
        })?;
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(profile_error(format!(
            "could not publish the Antigravity profile settings {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

/// Materializes a managed overlay profile and writes the auth-method settings file.
///
/// Host credentials are never read or copied here: the overlay projects the native home's shared
/// entries through single-layer symlinks and keeps only the instance's own credential files
/// local, and the returned paths stay below `accounts_root/<instance_id>`.
///
/// A [`StorageLayout::NativePrimary`] profile *is* the host's own `~/.gemini`; preparing it would
/// mutate the user's install, so it is refused rather than silently written to.
pub fn prepare_profile(
    directories: &AntigravityInstanceDirectories,
    auth: &AntigravityAuthConfig,
    _platform: AntigravityPlatform,
) -> Result<AntigravityProfile, ProviderError> {
    let Some(native_home) = directories.native_home.as_deref() else {
        return Err(ProviderError::Validation {
            message: format!(
                "Antigravity profile '{}' is the machine's own native GEMINI_HOME and must not \
                 be prepared; only a managed overlay is materialized.",
                directories.profile.display()
            ),
        });
    };
    let profile = AntigravityProfile::from_directories(directories);
    super::overlay::materialize_antigravity_overlay(native_home, &profile.gemini_home)?;
    ensure_private_directory(&profile.temp_directory)?;
    write_private_file(&profile.settings_path, &auth.profile_settings_json())?;
    normalize_and_mirror_cli_tokens(&profile, auth)?;
    Ok(profile)
}

/// Internal `auth_method` expected inside `agy` CLI's Go token files for personal Google OAuth.
///
/// ACP `settings.json` uses `"oauth-personal"`, whereas the Go CLI token store (`browser.go`)
/// rejects `"oauth-personal"` and only recognizes `"consumer"`.
const CLI_TOKEN_PERSONAL_AUTH_METHOD: &str = "consumer";

fn is_regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| !meta.file_type().is_symlink() && meta.is_file())
        .unwrap_or(false)
}

fn needs_personal_auth_method_fix(raw: Option<&serde_json::Value>) -> bool {
    match raw.and_then(serde_json::Value::as_str).map(str::trim) {
        None | Some("") | Some("oauth-personal") | Some("oauth") => true,
        Some(_) => false,
    }
}

fn needs_token_type_fix(token: &serde_json::Map<String, serde_json::Value>) -> bool {
    token
        .get("token_type")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .is_none_or(str::is_empty)
}

fn token_file_needs_normalization(value: &serde_json::Value, is_personal: bool) -> bool {
    let Some(root) = value.as_object() else {
        return false;
    };
    let Some(token) = root.get("token").and_then(serde_json::Value::as_object) else {
        return false;
    };
    needs_token_type_fix(token)
        || (is_personal && needs_personal_auth_method_fix(root.get("auth_method")))
}

fn normalize_cli_token_value(value: &mut serde_json::Value, is_personal: bool) -> bool {
    let Some(root) = value.as_object_mut() else {
        return false;
    };
    let Some(token) = root
        .get_mut("token")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    let mut changed = false;
    if needs_token_type_fix(token) {
        token.insert(
            "token_type".to_string(),
            serde_json::Value::String("Bearer".to_string()),
        );
        changed = true;
    }
    if is_personal && needs_personal_auth_method_fix(root.get("auth_method")) {
        root.insert(
            "auth_method".to_string(),
            serde_json::Value::String(CLI_TOKEN_PERSONAL_AUTH_METHOD.to_string()),
        );
        changed = true;
    }
    changed
}

/// Self-heals legacy or mis-tagged CLI OAuth tokens in place and mirrors them between
/// `antigravity-acp/antigravity-oauth-token` (read by `agy acp`) and
/// `jetski-standalone-oauth-token` at `GEMINI_HOME`.
///
/// Never follows symlinks and preserves every other field (`id_token_email`, `id_token`,
/// `writer_id`, and any non-legacy `auth_method`).
fn normalize_and_mirror_cli_tokens(
    profile: &AntigravityProfile,
    auth: &AntigravityAuthConfig,
) -> Result<(), ProviderError> {
    let standalone = profile.gemini_home.join("jetski-standalone-oauth-token");
    let is_personal = auth.auth_method == AntigravityAuthMethod::OAuthPersonal;

    let cli_exists = fs::symlink_metadata(&profile.cli_token_path).is_ok();
    let standalone_exists = fs::symlink_metadata(&standalone).is_ok();

    let source_path = if cli_exists && is_regular_non_symlink(&profile.cli_token_path) {
        &profile.cli_token_path
    } else if !cli_exists && standalone_exists && is_regular_non_symlink(&standalone) {
        &standalone
    } else {
        return Ok(());
    };

    let Ok(bytes) = fs::read(source_path) else {
        return Ok(());
    };
    let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(());
    };
    if value
        .as_object()
        .and_then(|root| root.get("token"))
        .and_then(serde_json::Value::as_object)
        .is_none()
    {
        return Ok(());
    }

    let changed = normalize_cli_token_value(&mut value, is_personal);
    let Ok(rendered) = serde_json::to_string_pretty(&value) else {
        return Ok(());
    };

    if !cli_exists || (source_path == &profile.cli_token_path && changed) {
        write_private_file(&profile.cli_token_path, &rendered)?;
    }

    let should_write_standalone = if !standalone_exists {
        true
    } else if is_regular_non_symlink(&standalone) {
        fs::read(&standalone)
            .ok()
            .and_then(|existing| serde_json::from_slice::<serde_json::Value>(&existing).ok())
            .is_some_and(|existing| token_file_needs_normalization(&existing, is_personal))
    } else {
        false
    };
    if should_write_standalone {
        write_private_file(&standalone, &rendered)?;
    }
    Ok(())
}

/// Returns true when the profile holds a saved Google/CLI sign-in.
///
/// Besides the ACP token files, the CLI keeps its Google OAuth material directly in the Gemini
/// home (`oauth_creds.json`, `google_accounts.json`, `jetski-standalone-oauth-token`). A
/// native-primary profile therefore counts as signed in when the host CLI is, without copying or
/// rewriting any credential.
pub fn has_saved_sign_in(profile: &AntigravityProfile) -> bool {
    profile.token_path.is_file()
        || profile.cli_token_path.is_file()
        || profile
            .gemini_home
            .join("jetski-standalone-oauth-token")
            .is_file()
        || profile.gemini_home.join("oauth_creds.json").is_file()
        || profile.gemini_home.join("google_accounts.json").is_file()
}

/// Removes only the profile's saved sign-in files.
///
/// Conversation databases, translations, and project files are deliberately left untouched.
pub fn remove_saved_sign_in(profile: &AntigravityProfile) -> Result<Vec<PathBuf>, ProviderError> {
    let mut removed = Vec::new();
    for path in [&profile.token_path, &profile.cli_token_path] {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(profile_error(format!(
                    "could not inspect the saved Antigravity sign-in {}: {error}",
                    path.display()
                )));
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(profile_error(format!(
                "refusing to delete a non-file Antigravity sign-in path {}",
                path.display()
            )));
        }
        fs::remove_file(path).map_err(|error| {
            profile_error(format!(
                "could not delete the saved Antigravity sign-in {}: {error}",
                path.display()
            ))
        })?;
        removed.push(path.clone());
    }
    Ok(removed)
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
