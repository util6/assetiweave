//! Read-only Cockpit Tools / T3 Code account discovery and safe import preview.
//!
//! Supported sources (never written to):
//! - `<T3 state dir>/settings.json` → `providerInstances` (codex / antigravity / claudeAgent);
//! - Cockpit Tools `codex_accounts.json` + `codex_accounts/*.json`;
//! - Cockpit Tools `claude_accounts.json` + `claude_accounts/*.json`.
//!
//! Imported instances reference their existing home directory where available;
//! raw cockpit account snapshots are stored only through the 0600 credential
//! store, never in SQLite.

use std::{
    collections::HashSet,
    fmt, fs,
    path::{Path, PathBuf},
};

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
};
use serde_json::Value;

use crate::{domain::ProviderInstanceRecord, error::ProviderServiceError, paths::PathAnchors};

/// Sandboxable import sources. Both directories are optional so tests can
/// provide only the fixture they exercise.
#[derive(Clone, Debug, Default)]
pub struct CockpitImportPaths {
    pub cockpit_data_dir: Option<PathBuf>,
    pub t3_state_dir: Option<PathBuf>,
}

impl CockpitImportPaths {
    pub fn new(cockpit_data_dir: Option<PathBuf>, t3_state_dir: Option<PathBuf>) -> Self {
        Self {
            cockpit_data_dir,
            t3_state_dir,
        }
    }

    /// Resolves Cockpit/T3 default locations from environment overrides.
    pub fn from_env() -> Self {
        let cockpit_data_dir = [
            "COCKPIT_TOOLS_DATA_DIR",
            "COCKPIT_TOOLS_TEST_DATA_DIR",
            "COCKPIT_TEST_DATA_DIR",
        ]
        .iter()
        .find_map(|key| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty())
        });
        let t3_state_dir = std::env::var_os("T3CODE_HOME")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .map(|root| root.join("userdata"))
            .or_else(|| dirs::home_dir().map(|home| home.join(".t3").join("userdata")));
        Self {
            cockpit_data_dir,
            t3_state_dir,
        }
    }
}

/// A discovered account candidate before database comparison.
#[derive(Clone)]
pub struct CockpitAccountCandidate {
    pub driver: DriverKind,
    pub instance_id: ProviderInstanceId,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub auth_method: Option<String>,
    pub shared_home_dir: Option<PortablePath>,
    pub isolated_dir: Option<PortablePath>,
    pub binary_override_path: Option<PortablePath>,
    pub default_model: Option<String>,
    pub accent_color: Option<String>,
    pub launch_args: Vec<String>,
    pub env_overrides: Vec<ProviderEnvVar>,
    /// Raw cockpit account snapshot written through the credential store only.
    pub credential: Option<Vec<u8>>,
    pub source: String,
}

impl fmt::Debug for CockpitAccountCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CockpitAccountCandidate")
            .field("driver", &self.driver)
            .field("instance_id", &self.instance_id)
            .field("display_name", &self.display_name)
            .field("account_identifier", &self.account_identifier)
            .field("auth_method", &self.auth_method)
            .field("source", &self.source)
            .field(
                "credential",
                &self
                    .credential
                    .as_ref()
                    .map(|bytes| format!("<{} bytes redacted>", bytes.len())),
            )
            .finish()
    }
}

impl CockpitAccountCandidate {
    /// Builds the persisted configuration; `credential_ref` is filled by the service.
    pub fn to_config(&self) -> ProviderInstanceConfig {
        let mut config = ProviderInstanceConfig::new(self.instance_id.clone(), self.driver.clone());
        config.display_name = self.display_name.clone();
        config.auth_method = self.auth_method.clone();
        config.account_identifier = self.account_identifier.clone();
        config.shared_home_dir = self.shared_home_dir.clone();
        config.isolated_dir = self.isolated_dir.clone();
        config.binary_override_path = self.binary_override_path.clone();
        config.default_model = self.default_model.clone();
        config.accent_color = self.accent_color.clone();
        config.launch_args = self.launch_args.clone();
        config.env_overrides = self.env_overrides.clone();
        config
    }

    fn account_key(&self) -> Option<String> {
        self.account_identifier
            .as_deref()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CockpitImportItemStatus {
    New,
    AlreadyImported,
    Conflict,
}

#[derive(Clone, Debug)]
pub struct CockpitImportPreviewItem {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    pub display_name: Option<String>,
    pub account_identifier: Option<String>,
    pub source: String,
    pub status: CockpitImportItemStatus,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CockpitImportPreview {
    pub items: Vec<CockpitImportPreviewItem>,
    pub new_count: usize,
    pub already_imported_count: usize,
    pub conflict_count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct CockpitImportReport {
    pub imported: Vec<ProviderInstanceId>,
    pub skipped: usize,
    pub failed: Vec<CockpitImportFailure>,
}

#[derive(Clone, Debug)]
pub struct CockpitImportFailure {
    pub instance_id: ProviderInstanceId,
    pub message: String,
}

/// Stateless parser/classifier for Cockpit imports.
#[derive(Clone, Debug)]
pub struct CockpitImporter {
    anchors: PathAnchors,
}

impl CockpitImporter {
    pub fn new(anchors: PathAnchors) -> Self {
        Self { anchors }
    }

    /// Discovers candidates from both T3 provider instances and cockpit account stores.
    pub fn discover(
        &self,
        paths: &CockpitImportPaths,
    ) -> Result<Vec<CockpitAccountCandidate>, ProviderServiceError> {
        let mut candidates = Vec::new();
        if let Some(state_dir) = paths.t3_state_dir.as_deref() {
            candidates.extend(self.discover_t3_instances(state_dir)?);
        }
        if let Some(data_dir) = paths.cockpit_data_dir.as_deref() {
            candidates.extend(self.discover_cockpit_accounts(
                data_dir,
                DriverKind::Codex,
                "codex_accounts.json",
                "codex_accounts",
            )?);
            candidates.extend(self.discover_cockpit_accounts(
                data_dir,
                DriverKind::Claude,
                "claude_accounts.json",
                "claude_accounts",
            )?);
            candidates.extend(self.discover_cockpit_accounts(
                data_dir,
                DriverKind::Antigravity,
                "antigravity_accounts.json",
                "antigravity_accounts",
            )?);
        }
        Ok(dedupe_candidates(candidates))
    }

    /// Classifies discovered candidates against existing control-plane instances.
    pub fn preview(
        &self,
        candidates: Vec<CockpitAccountCandidate>,
        existing: &[ProviderInstanceRecord],
    ) -> CockpitImportPreview {
        let mut preview = CockpitImportPreview::default();
        let mut seen_ids: HashSet<String> = HashSet::new();
        for candidate in candidates {
            let id = candidate.instance_id.clone();
            let id_text = id.to_string();
            let existing_by_id = existing
                .iter()
                .find(|record| record.config.instance_id == id);
            let existing_by_account = candidate.account_key().and_then(|key| {
                existing.iter().find(|record| {
                    record.config.driver == candidate.driver
                        && record
                            .config
                            .account_identifier
                            .as_deref()
                            .map(|value| value.trim().to_lowercase() == key)
                            .unwrap_or(false)
                })
            });

            let same_id_is_same_account = existing_by_id.is_some_and(|record| {
                record.config.driver == candidate.driver
                    && match (
                        candidate.account_key(),
                        record.config.account_identifier.as_deref(),
                    ) {
                        (Some(left), Some(right)) => left == right.trim().to_lowercase(),
                        (None, None) => true,
                        _ => false,
                    }
            });
            let (status, message) = if let Some(record) = existing_by_account {
                (
                    CockpitImportItemStatus::AlreadyImported,
                    Some(format!(
                        "same driver/account already imported as '{}'",
                        record.config.instance_id
                    )),
                )
            } else if same_id_is_same_account {
                (
                    CockpitImportItemStatus::AlreadyImported,
                    Some(format!("instance id '{}' is already imported", id_text)),
                )
            } else if let Some(record) = existing_by_id {
                (
                    CockpitImportItemStatus::Conflict,
                    Some(format!(
                        "instance id '{}' already belongs to driver '{}'",
                        record.config.instance_id, record.config.driver
                    )),
                )
            } else if seen_ids.contains(&id_text) {
                (
                    CockpitImportItemStatus::Conflict,
                    Some("duplicate instance id across cockpit sources".to_string()),
                )
            } else {
                (CockpitImportItemStatus::New, None)
            };
            seen_ids.insert(id_text);

            match status {
                CockpitImportItemStatus::New => preview.new_count += 1,
                CockpitImportItemStatus::AlreadyImported => preview.already_imported_count += 1,
                CockpitImportItemStatus::Conflict => preview.conflict_count += 1,
            }
            preview.items.push(CockpitImportPreviewItem {
                instance_id: id,
                driver: candidate.driver,
                display_name: candidate.display_name,
                account_identifier: candidate.account_identifier,
                source: candidate.source,
                status,
                message,
            });
        }
        preview
    }

    fn discover_t3_instances(
        &self,
        state_dir: &Path,
    ) -> Result<Vec<CockpitAccountCandidate>, ProviderServiceError> {
        let settings_path = state_dir.join("settings.json");
        if !settings_path.is_file() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&settings_path)?;
        let settings: Value = serde_json::from_str(&raw)?;
        let Some(instances) = settings.get("providerInstances").and_then(Value::as_object) else {
            return Ok(Vec::new());
        };

        let mut candidates = Vec::new();
        for (raw_id, entry) in instances {
            let Some(driver_raw) = entry.get("driver").and_then(Value::as_str) else {
                continue;
            };
            let driver = match DriverKind::parse(driver_raw) {
                Ok(driver) => driver,
                Err(_) => continue,
            };
            let config = entry.get("config").cloned().unwrap_or(Value::Null);
            let display_name = entry
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let instance_id = sanitize_instance_id(raw_id, &driver);

            let shared_home_dir = config
                .get("homePath")
                .and_then(Value::as_str)
                .map(|path| self.fold_path(path))
                .transpose()?;
            let isolated_dir = config
                .get("shadowHomePath")
                .and_then(Value::as_str)
                .map(|path| self.fold_path(path))
                .transpose()?;
            let binary_override_path = config
                .get("binaryPath")
                .and_then(Value::as_str)
                .map(|path| self.fold_path(path))
                .transpose()?;
            let env_overrides = config
                .get("environment")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| {
                            let name = row.get("name").and_then(Value::as_str)?.trim();
                            if name.is_empty() {
                                return None;
                            }
                            Some(ProviderEnvVar {
                                name: name.to_string(),
                                value: row
                                    .get("value")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_string(),
                                sensitive: false,
                                secret_ref: None,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let launch_args = config
                .get("launchArgs")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            candidates.push(CockpitAccountCandidate {
                driver,
                instance_id,
                display_name,
                account_identifier: config
                    .get("accountIdentifier")
                    .and_then(Value::as_str)
                    .or_else(|| config.get("email").and_then(Value::as_str))
                    .map(str::to_string),
                auth_method: config
                    .get("authMethod")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                shared_home_dir,
                isolated_dir,
                binary_override_path,
                default_model: config
                    .get("model")
                    .and_then(Value::as_str)
                    .or_else(|| config.get("defaultModel").and_then(Value::as_str))
                    .map(str::to_string),
                accent_color: entry
                    .get("accentColor")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                launch_args,
                env_overrides,
                credential: None,
                source: format!("t3:{}", settings_path.display()),
            });
        }
        Ok(candidates)
    }

    fn discover_cockpit_accounts(
        &self,
        data_dir: &Path,
        driver: DriverKind,
        index_file: &str,
        accounts_dir: &str,
    ) -> Result<Vec<CockpitAccountCandidate>, ProviderServiceError> {
        let mut account_ids: Vec<String> = Vec::new();
        let index_path = data_dir.join(index_file);
        if index_path.is_file() {
            let raw = fs::read_to_string(&index_path)?;
            if let Ok(index) = serde_json::from_str::<Value>(&raw) {
                if let Some(accounts) = index.get("accounts").and_then(Value::as_array) {
                    for account in accounts {
                        if let Some(id) = account.get("id").and_then(Value::as_str) {
                            account_ids.push(id.to_string());
                        }
                    }
                }
            }
        }

        let directory = data_dir.join(accounts_dir);
        if account_ids.is_empty() && directory.is_dir() {
            let mut entries: Vec<PathBuf> = fs::read_dir(&directory)?
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
                .collect();
            entries.sort();
            account_ids.extend(entries.iter().filter_map(|path| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(str::to_string)
            }));
        }

        let mut candidates = Vec::new();
        for account_id in account_ids {
            if !is_safe_identifier(&account_id) {
                continue;
            }
            let account_path = directory.join(format!("{account_id}.json"));
            if !account_path.is_file() {
                continue;
            }
            let credential = fs::read(&account_path)?;
            let account: Value = serde_json::from_slice(&credential).unwrap_or(Value::Null);
            let email = account
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            let display_name = account
                .get("display_name")
                .or_else(|| account.get("displayName"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| email.clone());
            let auth_method = account
                .get("auth_mode")
                .or_else(|| account.get("authMode"))
                .and_then(Value::as_str)
                .map(normalize_auth_mode);
            candidates.push(CockpitAccountCandidate {
                driver: driver.clone(),
                instance_id: sanitize_instance_id(&account_id, &driver),
                display_name,
                account_identifier: email,
                auth_method,
                shared_home_dir: None,
                isolated_dir: None,
                binary_override_path: None,
                default_model: None,
                accent_color: None,
                launch_args: Vec::new(),
                env_overrides: Vec::new(),
                credential: Some(credential),
                source: format!("cockpit:{}", account_path.display()),
            });
        }
        Ok(candidates)
    }

    fn fold_path(&self, raw: &str) -> Result<PortablePath, ProviderServiceError> {
        self.anchors.fold_portable(Path::new(raw.trim()))
    }
}

fn dedupe_candidates(candidates: Vec<CockpitAccountCandidate>) -> Vec<CockpitAccountCandidate> {
    let mut seen_ids = HashSet::new();
    let mut seen_accounts = HashSet::new();
    let mut deduped = Vec::new();
    for candidate in candidates {
        let id = candidate.instance_id.to_string();
        let account = candidate
            .account_key()
            .map(|key| format!("{}:{key}", candidate.driver));
        if seen_ids.contains(&id) {
            continue;
        }
        if let Some(account) = account.as_ref() {
            if !seen_accounts.insert(account.clone()) {
                continue;
            }
        }
        seen_ids.insert(id);
        deduped.push(candidate);
    }
    deduped
}

fn normalize_auth_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chatgpt" | "oauth" | "oauth_personal" | "oauth-personal" | "clerk" => "oauth".to_string(),
        "api_key" | "api-key" | "apikey" => "api_key".to_string(),
        "" => "oauth".to_string(),
        other => other.to_string(),
    }
}

fn is_safe_identifier(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.contains(['/', '\\'])
        && !raw.contains("..")
        && raw
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

fn sanitize_instance_id(raw: &str, driver: &DriverKind) -> ProviderInstanceId {
    let mut normalized = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            normalized.push(ch);
        } else if !normalized.ends_with('-') {
            normalized.push('-');
        }
    }
    let normalized = normalized.trim_matches('-');
    let mut candidate = if normalized.is_empty() {
        driver.as_str().to_string()
    } else if normalized.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
        normalized.to_string()
    } else {
        format!("p-{normalized}")
    };
    candidate.truncate(64);
    ProviderInstanceId::parse(candidate)
        .unwrap_or_else(|_| ProviderInstanceId::default_for_driver(driver))
}

#[cfg(test)]
#[path = "cockpit_tests.rs"]
mod tests;
