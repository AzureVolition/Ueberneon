//! Markdown page I/O.
//!
//! Markdown files are the authority for Wiki body text. Metadata lives in
//! SQLite; the YAML frontmatter in a page is a human-readable mirror, not the
//! source of truth for structure.

use std::path::Path;

use anyhow::{Context, Result};

/// Split a Markdown document into (frontmatter, body).
pub fn split_frontmatter(raw: &str) -> (Option<&str>, &str) {
    let Some(rest) = raw.strip_prefix("---\n") else {
        return (None, raw);
    };
    let Some(end) = rest.find("\n---") else {
        return (None, raw);
    };
    let (front, tail) = rest.split_at(end);
    let body = tail
        .strip_prefix("\n---")
        .and_then(|t| t.strip_prefix('\n'))
        .unwrap_or("");
    (Some(front), body)
}

pub fn read_page(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))
}

/// Write a page atomically: write to a temp file in the same directory, then
/// rename. This keeps the old content intact if the process dies mid-write.
pub fn write_page_atomic(path: &Path, content: &str) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("page path has no parent: {}", path.display()))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("page")
    ));
    std::fs::write(&tmp, content).with_context(|| format!("failed to write {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("failed to rename into {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_is_split_and_body_preserved() {
        let raw = "---\nid: linear-transformation\ntitle: 线性映射\n---\n\n# 线性映射\n\n定义……\n";
        let (front, body) = split_frontmatter(raw);
        assert!(front.unwrap().contains("id: linear-transformation"));
        assert!(body.starts_with("\n# 线性映射"));

        let (none, body) = split_frontmatter("# 无 frontmatter\n");
        assert!(none.is_none());
        assert_eq!(body, "# 无 frontmatter\n");
    }

    #[test]
    fn atomic_write_replaces_content() {
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-md-{}",
            crate::store::Store::next_id("t")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("page.md");

        write_page_atomic(&path, "v1").unwrap();
        assert_eq!(read_page(&path).unwrap(), "v1");
        write_page_atomic(&path, "v2").unwrap();
        assert_eq!(read_page(&path).unwrap(), "v2");

        // No leftover temp files.
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp file left behind");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
