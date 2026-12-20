use crate::backend::domain::conversations::projection::{
    project_conversation_content_nodes, ConversationCard, ConversationContentNodeCandidate,
};
use crate::backend::domain::conversations::DomainEvent;
use crate::backend::domain::conversations::{
    ConversationBlockDetail, ConversationBlockLocator, ConversationCardRenderer,
    ConversationContentNode, ConversationRecordKind, ConversationSearchCardType,
    ConversationSearchHit, ConversationSearchPage, ConversationSessionDetail,
    ConversationSessionListItem, ConversationTurnDetail,
};
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterCatalogRelease, ConversationAdapterKind,
    ConversationAdapterPackage, ConversationAdapterPackageOrigin,
    ConversationAdapterPackageVersion, ConversationAdapterRuntimeGateStatus,
    ConversationAdapterTrustState, ConversationCardKindDefinition, ConversationPart,
    ConversationSession, ConversationSourceKind, ConversationStream, ConversationSyncStatus,
    ConversationTurn, NormalizedConversationSession,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::{sqlite::SqliteRow, AssertSqlSafe, Executor, FromRow, Sqlite, SqlitePool, Transaction};
use std::collections::{BTreeMap, BTreeSet};

use crate::backend::store::codec::{decode_enum, decode_json, encode_enum, encode_json};

pub use super::search_index_repo::bump_conversation_search_source_revision_sqlx_tx;

pub mod adapters;
pub mod block_details;
pub mod cleanup;
pub mod common;
pub mod content_details;
pub mod import;
pub mod import_advanced;
pub mod import_prune;
pub mod import_records;
pub mod import_single;
pub mod model_tags;
pub mod observations;
pub mod outline;
pub mod package_releases;
pub mod packages;
pub mod prefixes;
pub mod prefixes_any;
pub mod projection;
pub mod reproject;
pub mod row_mappers;
pub mod search_cards;
pub mod search_records;
pub mod search_snippets;
pub mod sessions;
pub mod short_id;
pub mod sql_constants;
pub mod streams;
pub mod sync_cursors;
pub mod triad_keys;
pub mod triad_locator;
pub mod triad_update;

pub use adapters::*;
pub use block_details::*;
pub use cleanup::*;
pub use common::*;
pub use content_details::*;
pub use import::*;
pub(crate) use import_records::*;
pub use model_tags::*;
pub use observations::*;
pub use outline::*;
pub use package_releases::*;
pub use packages::*;
pub use prefixes::*;
pub use projection::*;
pub use reproject::*;
pub use search_cards::*;
pub use sessions::*;
pub use short_id::*;
pub use sql_constants::*;
pub use streams::*;
pub use sync_cursors::*;
pub use triad_locator::*;

#[cfg(test)]
#[path = "../conversation_repo_tests.rs"]
mod tests;

#[cfg(test)]
mod adversarial_tests;
