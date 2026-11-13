//! 文档卫生：被推翻的文档必须归档，不能留在原位挂一块「历史」横幅。
//!
//! 原因（真实事故）：`docs/refactor-plan.md` 与 `docs/prd-v1-alignment.md` 曾经各挂一句
//! 「历史，仅供追溯，状态不再更新」，但仍在 `docs/` 根下、仍被引用；新会话读它们，
//! 于是又学会了已经废掉的「晋升流程」与「多个入口」。
//!
//! 规矩：`git mv` 到 `docs/archive/`，并改掉所有引用。这条测试只查"有没有留在原位"。

use std::fs;
use std::path::{Path, PathBuf};

/// 只在原位出现才算违规；这些目录是日志与档案，允许出现该措辞。
const EXEMPT_DIRS: [&str; 3] = ["archive", "changes", "reviews"];

/// 出现这个词就说明这份文档在自称"过时"。
const STALE_MARKER: &str = "历史，仅供追溯";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/desktop 的祖父目录就是仓库根")
        .to_path_buf()
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| EXEMPT_DIRS.contains(&name))
            {
                continue;
            }
            markdown_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

#[test]
fn no_stale_document_stays_in_place() {
    let root = repo_root();
    let mut files = Vec::new();
    markdown_files(&root.join("docs"), &mut files);

    let mut offenders = Vec::new();
    for path in files {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if text.contains(STALE_MARKER) {
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            offenders.push(rel);
        }
    }

    assert!(
        offenders.is_empty(),
        "这些文档自称过时却还留在原位：{offenders:?}\n\
         把它们 `git mv` 到 docs/archive/，并改掉所有引用；不要在 doc 里挂横幅。"
    );
}
