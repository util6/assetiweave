use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// How a shared provider runtime was obtained.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeSource {
    /// Discovered on the host `PATH`.
    SystemPath,
    /// Installed into the app-managed runtimes directory.
    Managed,
}

impl RuntimeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemPath => "system_path",
            Self::Managed => "managed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "system_path" => Some(Self::SystemPath),
            "managed" => Some(Self::Managed),
            _ => None,
        }
    }
}

/// Persisted record of one shared provider runtime per driver family.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderRuntimeRecord {
    pub driver: DriverKind,
    pub source: RuntimeSource,
    pub binary_path: Option<String>,
    pub managed_dir: Option<String>,
    pub version: Option<String>,
    pub updated_at: DateTime<Utc>,
}

/// Persisted multi-account provider instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderInstanceRecord {
    pub config: ProviderInstanceConfig,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProviderInstanceRecord {
    pub fn new(config: ProviderInstanceConfig, now: DateTime<Utc>) -> Self {
        Self {
            config,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn instance_id(&self) -> &ProviderInstanceId {
        &self.config.instance_id
    }

    pub fn driver(&self) -> &DriverKind {
        &self.config.driver
    }
}

impl ProviderRuntimeRecord {
    pub fn driver_str(&self) -> &str {
        self.driver.as_str()
    }
}

/// User-configured HTTP quota endpoint bound to a provider instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderQuotaSource {
    pub instance_id: ProviderInstanceId,
    pub endpoint: String,
    pub label: String,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
#[path = "domain_tests.rs"]
mod tests;
