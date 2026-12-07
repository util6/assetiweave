//! Control-plane service methods for configuring the ACP marketplace registry source.
//!
//! Keeping this surface on [`ProviderService`] ensures desktop commands and any
//! future callers share the exact validation, storage key and precedence rules
//! without touching [`ProviderRepository`] directly (ADR-0016).

use crate::{
    acp_market::{validate_registry_source, AcpRegistrySource, ACP_REGISTRY_SOURCE_SETTING_KEY},
    error::ProviderServiceError,
    service::ProviderService,
};

impl ProviderService {
    /// Resolves the effective ACP registry source and its precedence origin.
    pub async fn acp_market_registry_source(
        &self,
    ) -> Result<AcpRegistrySource, ProviderServiceError> {
        AcpRegistrySource::load(self.repository(), None).await
    }

    /// Validates and persists a custom ACP registry source, then returns the
    /// resolved view (which still lets an explicit env override outrank it).
    pub async fn set_acp_market_registry_source(
        &self,
        raw: &str,
    ) -> Result<AcpRegistrySource, ProviderServiceError> {
        let source = validate_registry_source(raw)?;
        self.repository()
            .put_setting(ACP_REGISTRY_SOURCE_SETTING_KEY, &source)
            .await?;
        self.acp_market_registry_source().await
    }

    /// Removes any persisted custom ACP registry source and returns the
    /// resolved effective source.
    pub async fn reset_acp_market_registry_source(
        &self,
    ) -> Result<AcpRegistrySource, ProviderServiceError> {
        self.repository()
            .delete_setting(ACP_REGISTRY_SOURCE_SETTING_KEY)
            .await?;
        self.acp_market_registry_source().await
    }
}
