//! Markdown page I/O.
//!
//! Markdown files are the authority for Wiki body text. Metadata lives in
//! SQLite; the YAML frontmatter in a page is a human-readable mirror, not the
//! source of truth for structure.

use std::path::{Path, PathBuf};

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

/// 从 frontmatter 里取一个键的值（去引号、空值当没有）。
pub fn frontmatter_field(front: &str, key: &str) -> Option<String> {
    front.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key)
            .then(|| value.trim().trim_matches('"').to_string())
            .filter(|value| !value.is_empty())
    })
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

// ── 编辑草稿：vim 式交换文件 ─────────────────────────────────────────────────
//
// 未保存的编辑写在页面旁边：`伽罗瓦群.md` → `伽罗瓦群.md.swp`（前置点的是 vim
// 自己的 `.伽罗瓦群.md.swp`，两者不撞）。崩溃恢复靠它，不靠 SQLite——库从来没
// 记过正文草稿（`docs/changes/2026-12-09-knowledge-path-tabs.md` D10）。

/// 一份未保存的编辑。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapDraft {
    /// 写草稿时磁盘上那份 `.md` 的 mtime（毫秒）。
    ///
    /// 它是「打开期间文件也被外部改过」的唯一凭据：对不上就不能默认恢复，
    /// 否则会把外部编辑器里的新内容盖掉。
    pub base_mtime_ms: u64,
    pub body: String,
    /// 摘要（frontmatter 的 `description:`）。
    ///
    /// 摘要和正文一样是「人还没保存的那部分」，所以草稿必须一起收：只保正文的话，
    /// 崩溃后恢复出来的是一份**半新半旧**的文档——正文是新的、摘要是磁盘上旧的，
    /// 谁也判断不了哪一半对。旧草稿没有这个键，读回来就是 `None`（兼容）。
    pub description: Option<String>,
}

/// `<文件名>.md` → `<文件名>.md.swp`。
pub fn swap_path_for(md: &Path) -> PathBuf {
    let name = md.file_name().and_then(|n| n.to_str()).unwrap_or("page");
    md.with_file_name(format!("{name}.swp"))
}

/// 文件的 mtime（毫秒，自 epoch）。文件不存在时报错。
pub fn modified_ms(path: &Path) -> Result<u64> {
    let modified = std::fs::metadata(path)
        .with_context(|| format!("failed to stat {}", path.display()))?
        .modified()
        .with_context(|| format!("no mtime on {}", path.display()))?;
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .map_err(|e| anyhow::anyhow!("mtime before epoch on {}: {e}", path.display()))
}

/// 写草稿。与正文一样是原子替换：崩在写草稿的半路，留下的要么是旧草稿，要么是新草稿。
pub fn write_swap(md: &Path, draft: &SwapDraft) -> Result<()> {
    let mut raw = format!("---\nbase-mtime: {}\n", draft.base_mtime_ms);
    if let Some(description) = draft
        .description
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        raw.push_str(&format!("description: {description}\n"));
    }
    raw.push_str(&format!("---\n{}", draft.body));
    write_page_atomic(&swap_path_for(md), &raw)
}

/// 读草稿。没有交换文件时是 `None`（不是错误）。
pub fn read_swap(md: &Path) -> Result<Option<SwapDraft>> {
    let path = swap_path_for(md);
    if !path.exists() {
        return Ok(None);
    }
    let raw = read_page(&path)?;
    let (front, body) = split_frontmatter(&raw);
    let Some(front) = front else {
        return Err(anyhow::anyhow!(
            "交换文件没有 frontmatter：{}",
            path.display()
        ));
    };
    let base_mtime_ms = front
        .lines()
        .find_map(|line| line.trim().strip_prefix("base-mtime:"))
        .and_then(|value| value.trim().parse::<u64>().ok())
        .ok_or_else(|| anyhow::anyhow!("交换文件缺少 base-mtime：{}", path.display()))?;
    Ok(Some(SwapDraft {
        base_mtime_ms,
        description: frontmatter_field(front, "description"),
        body: body.to_string(),
    }))
}

/// 删草稿。没有就当作成功——保存成功后调它，不该因为「本来就没草稿」而报错。
pub fn remove_swap(md: &Path) -> Result<()> {
    let path = swap_path_for(md);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("failed to remove {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ueberneon-swap-{tag}-{}",
            crate::store::Store::next_id("t")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_swap_lives_next_to_its_page_and_round_trips() {
        let dir = temp_dir("roundtrip");
        let md = dir.join("伽罗瓦群.md");
        write_page_atomic(&md, "---\nid: c1\ntitle: 伽罗瓦群\n---\n\n旧正文\n").unwrap();
        let base = modified_ms(&md).unwrap();

        // 没有草稿时是 None，不是错误。
        assert_eq!(read_swap(&md).unwrap(), None);

        let draft = SwapDraft {
            base_mtime_ms: base,
            body: "改了一半的正文\n\n第二段\n".into(),
            description: Some("改到一半的摘要".into()),
        };
        write_swap(&md, &draft).unwrap();
        assert_eq!(
            swap_path_for(&md),
            dir.join("伽罗瓦群.md.swp"),
            "草稿与正文同目录，且带上原文件后缀"
        );
        assert_eq!(read_swap(&md).unwrap(), Some(draft), "正文要原样读回");

        remove_swap(&md).unwrap();
        assert_eq!(read_swap(&md).unwrap(), None);
        // 幂等：再删一次不算错。
        remove_swap(&md).unwrap();

        // 正文没被碰过。
        assert!(read_page(&md).unwrap().contains("旧正文"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 旧草稿没有 description 键：读回来是 None，不是错误（兼容）。
    #[test]
    fn an_old_swap_without_a_description_still_reads() {
        let dir = temp_dir("swap-old");
        let md = dir.join("page.md");
        write_page_atomic(&md, "正文\n").unwrap();
        std::fs::write(
            dir.join("page.md.swp"),
            "---\nbase-mtime: 42\n---\n草稿正文\n",
        )
        .unwrap();

        let draft = read_swap(&md).unwrap().expect("旧草稿要能读");
        assert_eq!(draft.base_mtime_ms, 42);
        assert_eq!(draft.description, None);
        assert_eq!(draft.body, "草稿正文\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swap_without_base_mtime_is_an_error_not_a_silent_discard() {
        let dir = temp_dir("broken");
        let md = dir.join("page.md");
        write_page_atomic(&md, "正文\n").unwrap();
        std::fs::write(dir.join("page.md.swp"), "没有 frontmatter 的草稿").unwrap();

        let error = read_swap(&md).unwrap_err().to_string();
        assert!(error.contains("frontmatter"), "{error}");

        std::fs::write(
            dir.join("page.md.swp"),
            "---\ntitle: 少了 base-mtime\n---\n正文\n",
        )
        .unwrap();
        let error = read_swap(&md).unwrap_err().to_string();
        assert!(error.contains("base-mtime"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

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
