//! Transitional `providers` Tauri command surface (#378).
//!
//! This is the minimum skeleton that proves the desktop host's
//! `AppState.provider_service` is reachable from IPC. The full "运行时管理"
//! workspace command set (#379) and the ACP marketplace lifecycle (#380) build on
//! this module — do not grow it here.

pub(crate) mod instances;
pub(crate) use instances::*;
