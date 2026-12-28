use crate::model::projection::{
    project_conversation_content_nodes, ConversationCard, ConversationContentNodeCandidate,
};
use crate::model::{
    ConversationAdapter, ConversationAdapterPackage, ConversationCardKindDefinition,
    ConversationPart, ConversationSession, ConversationSourceKind, ConversationStream,
    ConversationSyncStatus, ConversationTurn, NormalizedConversationSession,
};
use crate::model::{
    ConversationBlockDetail, ConversationBlockLocator, ConversationCardRenderer,
    ConversationContentNode, ConversationRecordKind, ConversationSessionDetail,
    ConversationSessionListItem, ConversationTurnDetail,
};
use asset_core::db::{StoreError, StoreResult};
use asset_core::events::DomainEvent;
use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::{sqlite::SqliteRow, AssertSqlSafe, FromRow, Sqlite, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

use asset_core::db::codec::{decode_enum, decode_json, encode_enum};

pub mod block_details;
pub mod common;
pub mod content_details;
pub mod import;
pub mod import_advanced;
pub mod import_prune;
pub mod import_records;
pub mod import_single;
pub mod import_stream;
pub mod observations;
pub mod outline;
pub mod prefixes;
pub mod prefixes_any;
pub mod projection;
pub mod row_mappers;
pub mod sessions;
pub mod short_id;
pub mod sql_constants;
pub mod streams;
pub mod sync_cursors;

pub use block_details::*;
pub use common::*;
pub use content_details::*;
pub use import::*;
pub(crate) use import_records::*;
pub use import_stream::ConversationStreamImporter;
pub use observations::*;
pub use outline::*;
pub use prefixes::*;
pub use projection::*;
pub use sessions::*;
pub use short_id::*;
pub use sql_constants::*;
pub use streams::*;
pub use sync_cursors::*;

#[cfg(test)]
#[path = "../conversation_repo_tests.rs"]
mod tests;

#[cfg(test)]
mod adversarial_tests;
