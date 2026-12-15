//! Markdown page I/O.
//!
//! Markdown files are the authority for Wiki body text. Metadata lives in
//! SQLite; the YAML frontmatter in a page is a human-readable mirror, not the
//! source of truth for structure.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Split a Markdown document into (frontmatter, body).
pub fn split_frontmatter(raw: &str) -> (Option<&str>, &str) {
    let Some(rest) = raw
        .strip_prefix("---\n")
        .or_else(|| raw.strip_prefix("---\r\n"))
    else {
        return (None, raw);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            let front = rest[..offset].trim_end_matches(['\r', '\n']);
            return (Some(front), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, raw)
}

/// 从 frontmatter 里取一个键的值（去引号、空值当没有）。
pub fn frontmatter_field(front: &str, key: &str) -> Option<String> {
    let value = front.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name == key).then(|| value.trim())
    })?;
    if value.is_empty() {
        return None;
    }
    let text = if value.starts_with('"') && value.ends_with('"') {
        serde_json::from_str::<String>(value).unwrap_or_else(|_| value.trim_matches('"').to_owned())
    } else if value.starts_with('\'') && value.ends_with('\'') && value.len() >= 2 {
        value[1..value.len() - 1].replace("''", "'")
    } else {
        value.to_owned()
    };
    (!text.trim().is_empty()).then_some(text)
}

/// 只更新指定的顶层字段。其他元数据及其缩进内容随文件原样保留。
pub(crate) fn update_header(
    front: Option<&str>,
    fields: &[(&str, Option<&str>)],
) -> Result<String> {
    let mut out = String::from("---\n");
    for (key, value) in fields {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            continue;
        };
        anyhow::ensure!(!value.contains(['\r', '\n']), "{key} 必须是单行文本");
        let quoted = value.contains(": ")
            || value.contains(" #")
            || value.starts_with([
                '#', '"', '\'', '[', '{', '!', '&', '*', '|', '>', '%', '@', '`',
            ])
            || value.ends_with(':');
        let scalar = if quoted {
            serde_json::to_string(value)?
        } else {
            value.to_string()
        };
        out.push_str(&format!("{key}: {scalar}\n"));
    }
    let mut replaced = false;
    for line in front.unwrap_or_default().lines() {
        if !line.starts_with(char::is_whitespace) && !line.is_empty() {
            replaced = line
                .split_once(':')
                .is_some_and(|(key, _)| fields.iter().any(|(name, _)| key == *name));
        }
        if !replaced {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("---\n");
    Ok(out)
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
    /// None 代表旧草稿未提供该字段，空字符串表示用户清空。
    pub english_name: Option<String>,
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
        raw.push_str(&format!(
            "description: {}\n",
            serde_json::to_string(description)?
        ));
    }
    if let Some(english) = &draft.english_name {
        raw.push_str(&format!(
            "english_name: {}\n",
            serde_json::to_string(english)?
        ));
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
        english_name: front
            .lines()
            .find_map(|line| line.strip_prefix("english_name:"))
            .map(|s| {
                serde_json::from_str::<String>(s.trim()).unwrap_or_else(|_| s.trim().to_string())
            }),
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
            english_name: Some("Galois group".into()),
            base_mtime_ms: base,
            body: "改了一半的正文\n\n第二段\n".into(),
            description: Some("\"带引号的摘要\"".into()),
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
        assert_eq!(draft.english_name, None);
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
    fn external_header_keeps_crlf_body_and_quoted_metadata() {
        let raw = "---\r\ntitle: \"A: \\\"B\\\"\"\r\nenglish_name: Group\r\ncustom: |\r\n  ---\r\n---\r\n原文\r\n";
        let (front, body) = split_frontmatter(raw);
        assert_eq!(body, "原文\r\n");
        let front = front.unwrap();
        assert_eq!(
            frontmatter_field(front, "title").as_deref(),
            Some("A: \"B\"")
        );
        assert_eq!(
            frontmatter_field(front, "english_name").as_deref(),
            Some("Group")
        );
        assert_eq!(split_frontmatter("---\n---\n正文"), (Some(""), "正文"));
        let raw = "---\ntext\n----\n正文";
        assert_eq!(split_frontmatter(raw), (None, raw));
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
