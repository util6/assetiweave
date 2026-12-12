use agent_contracts::{ContractValidationError, ProviderError};
use thiserror::Error;

/// Errors returned by the provider control-plane service.
#[derive(Debug, Error)]
pub enum ProviderServiceError {
    #[error("control-plane database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("control-plane migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("contract validation failed: {0}")]
    Contract(#[from] ContractValidationError),
    #[error("provider driver error: {0}")]
    Provider(#[from] ProviderError),
    #[error("HTTP quota error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("plugin registry error: {0}")]
    Registry(#[from] plugin_manager::RegistryError),
    #[error("package runner error: {0}")]
    PackageRunner(#[from] plugin_manager::PackageRunnerError),
    #[error("{entity} '{id}' was not found")]
    NotFound { entity: &'static str, id: String },
    #[error("{entity} '{id}' already exists")]
    AlreadyExists { entity: &'static str, id: String },
    #[error(
        "runtime '{driver}' cannot be removed while {instance_count} instance(s) still use it"
    )]
    RuntimeInUse { driver: String, instance_count: u64 },
    #[error(
        "runtime '{driver}' cannot be removed while {active_sessions} active session(s) still use it"
    )]
    RuntimeHasActiveSessions {
        driver: String,
        active_sessions: usize,
    },
    #[error("runtime '{driver}' is manually maintained and cannot be upgraded or uninstalled")]
    RuntimeManualOnly { driver: String },
    #[error("`{runner}` is required on this host to install a package runtime: {hint}")]
    RuntimeHostMissing { runner: String, hint: String },
    #[error("maintenance operation already running for '{target}'")]
    MaintenanceBusy { target: String },
    #[error("no adapter is registered for driver '{driver}'")]
    AdapterUnavailable { driver: String },
    #[error(
        "instance '{instance_id}' is this machine's native default slot and cannot be deleted or \
         demoted from native_primary; disable it instead"
    )]
    NativePrimaryProtected { instance_id: String },
    #[error(
        "driver '{driver}' already has a native-primary instance ('{existing}'); only one \
         instance per engine may use the machine's own vendor directories"
    )]
    NativePrimaryAlreadyExists { driver: String, existing: String },
    #[error("invalid provider request: {message}")]
    Invalid { message: String },
    #[error("credential storage failed: {message}")]
    Credential { message: String },
    #[error("HTTP quota endpoint returned status {status}: {message}")]
    QuotaHttpStatus { status: u16, message: String },
}

impl ProviderServiceError {
    /// Stable machine-readable error code for Tauri/CLI callers.
    pub fn code(&self) -> &str {
        match self {
            Self::Database(_) => "control_plane_database_error",
            Self::Migration(_) => "control_plane_migration_error",
            Self::Io(_) => "io_error",
            Self::Json(_) => "json_error",
            Self::Contract(_) => "contract_error",
            Self::Provider(err) => err.error_code(),
            Self::Http(_) => "http_quota_error",
            Self::Registry(_) => "plugin_registry_error",
            Self::PackageRunner(_) => "package_runner_error",
            Self::NotFound { .. } => "not_found",
            Self::AlreadyExists { .. } => "already_exists",
            Self::RuntimeInUse { .. } => "runtime_in_use",
            Self::RuntimeHasActiveSessions { .. } => "runtime_in_use",
            Self::RuntimeManualOnly { .. } => "runtime_manual_only",
            Self::RuntimeHostMissing { .. } => "runtime_host_missing",
            Self::MaintenanceBusy { .. } => "maintenance_busy",
            Self::AdapterUnavailable { .. } => "adapter_unavailable",
            Self::NativePrimaryProtected { .. } => "native_primary_protected",
            Self::NativePrimaryAlreadyExists { .. } => "native_primary_already_exists",
            Self::Invalid { .. } => "invalid_request",
            Self::Credential { .. } => "credential_error",
            Self::QuotaHttpStatus { .. } => "quota_http_status",
        }
    }

    /// Returns a concise user-facing message for the Tauri/CLI boundary.
    pub fn user_message(&self) -> String {
        self.to_string()
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid {
            message: message.into(),
        }
    }
}
