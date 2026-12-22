pub mod bootstrap;
pub mod database_space;
pub mod default_data;
pub mod defaults;
pub mod icons;
pub mod icons_acp_cache;
pub mod icons_registry;
pub mod navigation;
pub mod params;
pub mod state_revisions;
// 保持对外公开的子模块命名路径 `application::system::system` 不变。
pub mod settings_persistence;
#[allow(clippy::module_inception)]
pub mod system;
pub mod task_view;
pub mod tasks_public;
#[cfg(test)]
pub mod test_support;
pub mod utils;

pub use crate::backend::domain::system::navigation::{
    HeaderTabItem, LocalizedNavigationLabels, NavigationModel, RailMenuItem, SubNavItem,
};
pub use icons::{BrandIconsService, ResetBrandIconOverrideParams, SetBrandIconOverrideParams};
pub use icons_acp_cache::AcpMarketIconCandidate;
pub use icons_registry::{IconRegistrySourceView, SetIconRegistrySourceParams};
pub use task_view::{
    TaskActivityView, TaskCancelParams, TaskCapabilitiesView, TaskClearParams, TaskFailureView,
    TaskGetParams, TaskListParams, TaskMetricView, TaskRetryParams, TaskSkippedReasonView,
    TaskStageStepView, TaskStageView, TaskView,
};
