//! Dedicated read-only doorbell connection (#350 / T20).
//!
//! The resident host learns that another process (`aiwc`, a second desktop
//! instance) committed business state by watching `PRAGMA data_version` on one
//! long-lived connection of its own.
//!
//! Two hard rules make this work at zero cost:
//!
//! 1. **Never borrow from the shared `SqlitePool`.** `data_version` is a property
//!    of a single connection and only changes when *another* connection commits.
//!    A pooled connection is handed out and returned, so its value drifts for
//!    reasons that have nothing to do with business writes.
//! 2. **Open it read-only and keep it open.** Reconnecting resets `data_version`
//!    to the current generation, silently losing every change committed while the
//!    connection was down.
//!
//! `rusqlite` is used rather than `sqlx` because it exposes the raw open flags:
//! `SQLITE_OPEN_READ_ONLY` is a compile-time guarantee that this channel can never
//! mutate the database, and the host only ever runs single primary-key reads.

use crate::backend::domain::{StateDomain, StateRevisions};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

const SELECT_STATE_REVISIONS: &str =
    "SELECT domain, revision FROM state_revisions WHERE tenant_id = ?1";

/// How long a single doorbell read may wait on a writer's lock.
///
/// The check runs on a 2 s tick and on window focus, so waiting is never the right
/// answer: a busy database means "try again on the next tick".
const BUSY_TIMEOUT: Duration = Duration::from_millis(500);

/// One read-only connection used exclusively for change detection.
pub(crate) struct RevisionBell {
    connection: Connection,
}

impl RevisionBell {
    /// Open the read-only doorbell against `db_path`.
    ///
    /// Fails when the database or its WAL shared-memory file is not reachable;
    /// callers degrade to the focus-only path rather than blocking startup.
    pub(crate) fn open_read_only(db_path: &Path) -> rusqlite::Result<Self> {
        let connection = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        Ok(Self { connection })
    }

    /// The connection's change generation.
    ///
    /// Starts at `1` when the connection opens and increments whenever another
    /// connection commits. Reading it on this connection is a single cheap pragma
    /// and — critically — does not itself change it.
    pub(crate) fn data_version(&self) -> rusqlite::Result<i64> {
        self.connection
            .query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
    }

    /// Read one tenant's ~6 domain revisions.
    ///
    /// Missing domains read as `0`; identifiers this build does not know are
    /// ignored instead of erroring, so a newer writer cannot break an older host.
    pub(crate) fn read_revisions(&self, tenant_id: &str) -> rusqlite::Result<StateRevisions> {
        let mut statement = self.connection.prepare_cached(SELECT_STATE_REVISIONS)?;
        let mut rows = statement.query([tenant_id])?;
        let mut revisions = StateRevisions::new();
        while let Some(row) = rows.next()? {
            let domain: String = row.get(0)?;
            let revision: i64 = row.get(1)?;
            if let Some(domain) = StateDomain::parse(&domain) {
                revisions.set(domain, revision);
            }
        }
        Ok(revisions)
    }
}

#[cfg(test)]
#[path = "bell_tests.rs"]
mod tests;
