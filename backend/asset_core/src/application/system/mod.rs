pub mod bootstrap;
pub mod conversation_adapters;
pub mod database_space;
pub mod default_data;
pub mod defaults;
pub mod icons;
pub mod icons_acp_cache;
pub mod icons_registry;
pub mod legacy_plugin_ids;
pub mod params;
pub mod state_revisions;
// 保持对外公开的子模块命名路径 `application::system::system` 不变。
#[allow(clippy::module_inception)]
pub mod system;
pub mod task_view;
pub mod tasks_public;
pub mod tenant_activation;
pub mod tenants;
#[cfg(test)]
pub mod test_support;
pub mod utils;

pub use crate::backend::domain::system::navigation::{
    HeaderTabItem, LocalizedNavigationLabels, NavigationModel, RailMenuItem, SubNavItem,
};
pub use icons::{ResetBrandIconOverrideParams, SetBrandIconOverrideParams};
pub use icons_acp_cache::AcpMarketIconCandidate;
pub use icons_registry::{IconRegistrySourceView, SetIconRegistrySourceParams};
pub use task_view::{
    TaskActivityView, TaskCancelParams, TaskCapabilitiesView, TaskClearParams, TaskFailureView,
    TaskGetParams, TaskListParams, TaskMetricView, TaskRetryParams, TaskSkippedReasonView,
    TaskStageStepView, TaskStageView, TaskView,
};
