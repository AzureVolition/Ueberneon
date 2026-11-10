//! Workspace layout on disk.
//!
//! ```text
//! <workspace>/
//! ├── .app/            database.sqlite, logs/
//! ├── knowledge/       Markdown wiki pages (authority for body text)
//! ├── learner/         learner exports / snapshots (SQLite is authority)
//! ├── materials/
//! │   ├── originals/   imported files — NEVER modified
//! │   ├── artifacts/   parse output — regenerable
//! │   └── staging/     in-flight imports
//! └── cache/           thumbnails, rendered pages — disposable
//! ```

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Open (or create) a workspace rooted at `root`.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let ws = Self { root: root.into() };
        ws.ensure_layout()?;
        Ok(ws)
    }

    /// Default local workspace: `~/.ueberneon/knowledge-os/`
    ///
    /// Sits beside the legacy `~/.ueberneon/data.db` and `books/` so the new
    /// system never rewrites legacy state.
    pub fn default_local() -> Result<Self> {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        Self::open(PathBuf::from(home).join(".ueberneon").join("knowledge-os"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn app_dir(&self) -> PathBuf {
        self.root.join(".app")
    }

    pub fn db_path(&self) -> PathBuf {
        self.app_dir().join("database.sqlite")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.app_dir().join("logs")
    }

    pub fn knowledge_dir(&self) -> PathBuf {
        self.root.join("knowledge")
    }

    pub fn learner_dir(&self) -> PathBuf {
        self.root.join("learner")
    }

    pub fn materials_dir(&self) -> PathBuf {
        self.root.join("materials")
    }

    pub fn originals_dir(&self) -> PathBuf {
        self.materials_dir().join("originals")
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        self.materials_dir().join("artifacts")
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.materials_dir().join("staging")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn ensure_layout(&self) -> Result<()> {
        for dir in [
            self.app_dir(),
            self.logs_dir(),
            self.knowledge_dir(),
            self.learner_dir(),
            self.originals_dir(),
            self.artifacts_dir(),
            self.staging_dir(),
            self.cache_dir(),
        ] {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("failed to create {}", dir.display()))?;
        }
        Ok(())
    }

    /// Open the workspace database and apply schema migrations.
    pub fn open_db(&self) -> Result<rusqlite::Connection> {
        let path = self.db_path();
        let conn = rusqlite::Connection::open(&path)
            .with_context(|| format!("failed to open db: {}", path.display()))?;
        conn.execute_batch("PRAGMA journal_mode=WAL;")?;
        crate::apply_migrations(&conn)?;
        Ok(conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_creates_layout_and_persists() {
        let tmp = std::env::temp_dir().join(format!("ueberneon-ws-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        {
            let ws = Workspace::open(&tmp).unwrap();
            for dir in [
                ws.app_dir(),
                ws.knowledge_dir(),
                ws.learner_dir(),
                ws.originals_dir(),
                ws.artifacts_dir(),
                ws.staging_dir(),
                ws.cache_dir(),
            ] {
                assert!(dir.is_dir(), "missing dir: {}", dir.display());
            }

            // Data written now must survive a reopen.
            let conn = ws.open_db().unwrap();
            conn.execute(
                "INSERT INTO concepts (id,title,created_at,updated_at)
                 VALUES ('c1','线性映射','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }

        let ws = Workspace::open(&tmp).unwrap();
        let conn = ws.open_db().unwrap();
        let title: String = conn
            .query_row("SELECT title FROM concepts WHERE id='c1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "线性映射");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
