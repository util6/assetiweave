use asset_core::contracts::{AppError, AppResult as RuntimeAppResult};

pub(crate) fn parse_instance_id(
    raw: &str,
) -> RuntimeAppResult<agent_providers::ProviderInstanceId> {
    agent_providers::ProviderInstanceId::parse(raw)
        .map_err(|error| AppError::Validation(error.to_string()))
}
