//! SQLite connection management.
//!
//! Intentionally thin for Phase 0; repositories (concept / learner / material /
//! proposal) land in Phase 1+.

use anyhow::Result;
use rusqlite::Connection;

/// Open an in-memory database with the full schema applied (tests, tooling).
pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    crate::apply_migrations(&conn)?;
    Ok(conn)
}

/// Open a file-backed database with the full schema applied.
pub fn open(path: impl AsRef<std::path::Path>) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL;")?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    crate::apply_migrations(&conn)?;
    Ok(conn)
}
