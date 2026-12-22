#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Top-level in-process composition root (ADR-0029 / T07).
//!
//! `asset_service` owns the single `AppService` / `AppHost` orchestration
//! boundary and workbench navigation tables. Domain slices remain exposed
//! through namespace submodules; no root-level wildcard re-export is allowed.

mod bootstrap;
mod database_space;
mod delegates;
mod host;
mod service;
mod settings;
mod shutdown;
mod state_revisions;
mod system;
mod task_retry;
mod tasks_public;
pub mod workbench;

pub use asset_core::application::{AppError, AppResult};
pub use host::{current_process_runtime, install_process_runtime, AppHost, AppRuntime, RuntimeRole};
pub use service::AppService;

/// 内核运行时视界（零业务 `KernelRuntime` 及运行时配置）。
pub mod kernel {
    pub use asset_core::infrastructure::runtime::{
        KernelRuntime, RuntimeConfig, ShutdownReport, ShutdownState,
    };
    pub use asset_core::store::Database;
}

/// 品牌图标纵切能力（T08 前暂由 `asset_core` 承载）。
pub mod brand_icons {
    pub use ::brand_icons::{
        AcpMarketIconCandidate, BrandIconCatalogEntry, BrandIconEntry, BrandIconOverride,
        BrandIconRegistryView, BrandIconSource, BrandIconsService, IconRegistrySourceView,
        LegacyShortcutIconRow, ResetBrandIconOverrideParams, SetBrandIconOverrideParams,
        SetIconRegistrySourceParams, migrate_legacy_shortcut_icons_once,
        seed_builtin_brand_icons_on_startup,
    };
}

/// Skills 纵切能力（T09 前暂由 `asset_core` 承载）。
pub mod skills {
    pub use asset_core::application::catalog;
    pub use asset_core::application::mounting;
}

/// Accounts 纵切能力（T10 前暂由 `asset_core` 承载）。
pub mod accounts {
    pub use asset_core::application::accounts;
}

/// Conversations 纵切能力（T11 前暂由 `asset_core` 承载）。
pub mod conversations {
    pub use asset_core::application::conversations;
}

/// Memory 纵切能力（T12 前暂由 `asset_core` 承载）。
pub mod memory {
    pub use asset_core::application::memory;
}

/// Web bridge 纵切能力（T13 前暂由 `asset_core` 承载）。
pub mod web_bridge {
    pub use asset_core::application::web_bridge;
}

/// Agents 编排胶水（T14 前暂由 `asset_core` 承载）。
pub mod agents {
    pub use asset_core::application::agents;
}
