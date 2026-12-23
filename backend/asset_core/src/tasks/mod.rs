pub mod task_activity;
pub mod task_context;
pub mod task_metrics;
pub mod task_models;
pub mod task_pipeline;
pub mod task_pool;
pub mod task_process;
pub mod task_rollback;
pub mod task_runner;
pub mod task_runtime_external;
pub mod task_runtime_query;
pub mod task_runtime_stages;
pub mod task_view;
// 保持对外公开的子模块命名路径 `tasks::tasks` 不变。
#[allow(clippy::module_inception)]
pub mod tasks;

#[allow(unused_imports)]
pub use crate::contracts::InfraError;
pub use crate::contracts::InfraResult;
pub use task_activity::*;
pub use task_metrics::*;
pub use task_pipeline::*;
pub use task_pool::*;
pub use task_process::*;
pub use task_rollback::*;
pub use task_runner::*;
pub use task_view::*;
pub use tasks::*;
