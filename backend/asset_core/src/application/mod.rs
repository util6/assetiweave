pub mod account_ports;
pub mod agents;
pub mod memory;
pub mod system;

pub mod error;
pub mod prelude;
#[cfg(test)]
pub(crate) mod test_asset_service;
#[cfg(test)]
pub use crate::application::test_asset_service::AppService;

pub use error::{AppError, AppResult};

#[cfg(test)]
mod tests;

pub use system::params::{
    BackgroundTaskGetParams, InitializeAppLocaleParams, LogsGetSnapshotParams,
    LogsWriteOperationParams, SaveAppSettingsParams, UpdateNavigationModelParams,
};
pub use system::state_revisions::StateRevisionsView;
