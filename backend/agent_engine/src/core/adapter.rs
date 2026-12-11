//! Shared runtime scaffolding for every [`agent_contracts::ProviderAdapter`].
//!
//! The framework keeps routing keyed by [`ProviderInstanceId`] instead of a bare driver kind so
//! concurrent accounts of the same provider can never cross-contaminate. It also centralizes
//! honest capability checks and [`PromptPacker`] injection.

use std::sync::Arc;

use agent_contracts::provider::InteractionMode;
use agent_contracts::{
    DriverKind, PackedPrompt, PromptContextNote, PromptPackInput, PromptPacker,
    ProviderCapabilities, ProviderError, ProviderInstanceConfig, ProviderInstanceId,
    ProviderThreadBinding, ProviderThreadId, StorageLayout, StandardPromptPacker,
};

/// Runtime support shared by all adapters.
pub struct AdapterRuntime {
    config: ProviderInstanceConfig,
    capabilities: ProviderCapabilities,
    packer: Arc<dyn PromptPacker>,
}

impl AdapterRuntime {
    /// Validates `config` and builds an adapter runtime with the default T3-compatible packer.
    pub fn new(
        config: ProviderInstanceConfig,
        capabilities: ProviderCapabilities,
    ) -> Result<Self, ProviderError> {
        Self::with_packer(config, capabilities, Arc::new(StandardPromptPacker))
    }

    /// Builds an adapter runtime with a caller-supplied prompt packer.
    pub fn with_packer(
        config: ProviderInstanceConfig,
        capabilities: ProviderCapabilities,
        packer: Arc<dyn PromptPacker>,
    ) -> Result<Self, ProviderError> {
        config
            .validate()
            .map_err(|error| ProviderError::Validation {
                message: error.to_string(),
            })?;
        Ok(Self {
            config,
            capabilities,
            packer,
        })
    }

    /// Returns the bound instance configuration.
    pub fn config(&self) -> &ProviderInstanceConfig {
        &self.config
    }

    /// Returns the owning account instance ID (the primary routing key).
    pub fn instance_id(&self) -> &ProviderInstanceId {
        &self.config.instance_id
    }

    /// Returns the driver family.
    pub fn driver_kind(&self) -> &DriverKind {
        &self.config.driver
    }

    /// Returns the instance storage layout.
    pub fn storage_layout(&self) -> StorageLayout {
        self.config.storage_layout
    }

    /// Returns the declared capabilities.
    pub fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    /// Rejects requests addressed to a different provider instance.
    pub fn assert_instance(&self, instance_id: &ProviderInstanceId) -> Result<(), ProviderError> {
        if instance_id == &self.config.instance_id {
            Ok(())
        } else {
            Err(ProviderError::Validation {
                message: format!(
                    "request targets instance '{instance_id}' but adapter owns '{}'",
                    self.config.instance_id
                ),
            })
        }
    }

    /// Requires a capability honestly advertised by the driver.
    pub fn require_capability(
        &self,
        supported: bool,
        capability: &str,
    ) -> Result<(), ProviderError> {
        if supported {
            Ok(())
        } else {
            Err(ProviderError::UnsupportedCapability {
                capability: capability.to_string(),
                message: format!(
                    "driver '{}' does not support {capability}",
                    self.config.driver
                ),
            })
        }
    }

    /// Builds an application/native thread binding scoped to this instance.
    pub fn binding(
        &self,
        provider_thread_id: ProviderThreadId,
        native_thread_id: Option<String>,
    ) -> ProviderThreadBinding {
        ProviderThreadBinding {
            provider_thread_id,
            driver: self.config.driver.clone(),
            instance_id: self.config.instance_id.clone(),
            native_thread_id,
            native_storage_root: self
                .config
                .isolated_dir
                .as_ref()
                .map(|path| path.as_str().to_string()),
        }
    }

    /// Packs clean user input using the injected [`PromptPacker`].
    pub fn pack_prompt(
        &self,
        raw_user_input: impl Into<String>,
        interaction_mode: InteractionMode,
        handoff_context: Option<String>,
        app_context: Vec<PromptContextNote>,
    ) -> PackedPrompt {
        self.packer.pack(&PromptPackInput {
            raw_user_input: raw_user_input.into(),
            interaction_mode,
            handoff_context,
            app_context,
        })
    }
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
mod tests;
