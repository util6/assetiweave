//! Crate-internal prelude for `conversations::service` modules.

pub(crate) use super::params::*;
pub(crate) use crate::domain::{
    ConversationAdapter, ConversationAdapterPackage, ConversationStream,
};
#[cfg(test)]
pub(crate) use crate::test_harness::AppService;
pub(crate) use asset_core::application::{AppError, AppResult};
pub(crate) use chrono::Utc;
pub(crate) use schemars::JsonSchema;
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use serde_json::{json, Value};
pub(crate) use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};
pub(crate) use uuid::Uuid;
