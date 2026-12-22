pub mod default_data;
pub mod defaults;
pub mod params;
pub mod state_revisions;
// 保持对外公开的子模块命名路径 `application::system::system` 不变。
pub mod settings_persistence;
pub mod task_view;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod utils;
pub mod validation;

pub use crate::backend::domain::system::navigation::{
    HeaderTabItem, LocalizedNavigationLabels, NavigationModel, RailMenuItem, SubNavItem,
};
pub use task_view::{
    TaskActivityView, TaskCancelParams, TaskCapabilitiesView, TaskClearParams, TaskFailureView,
    TaskGetParams, TaskListParams, TaskMetricView, TaskRetryParams, TaskSkippedReasonView,
    TaskStageStepView, TaskStageView, TaskView,
};
