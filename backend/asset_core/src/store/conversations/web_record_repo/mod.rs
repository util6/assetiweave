use crate::backend::domain::conversations::{
    ConversationRecordKind, ConversationSessionDetail, ConversationSessionListItem,
};
use crate::backend::domain::{
    ConversationSession, ConversationStream, NormalizedConversationSession,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Sqlite, SqlitePool, Transaction};
use std::collections::BTreeMap;

use super::conversation_repo::{ConversationImportResult, CONVERSATION_IMPORT_BATCH_SIZE};
use super::snapshot::{prepare_session_snapshot, replace_session_snapshot_sqlx_tx};

mod cleanup;
mod import;
mod list;
mod types_and_helpers;

pub use cleanup::*;
pub use import::*;
pub use list::*;
pub use types_and_helpers::*;

#[cfg(test)]
#[path = "../web_record_repo_tests.rs"]
mod tests;
