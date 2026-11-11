//! Material acquisition — the Agent's leg into the legal-source providers.
//!
//! Discovery is unrestricted; downloading is gated to public-domain /
//! open-license sources (enforced inside the providers, not here). Importing a
//! downloaded file always goes through `MaterialService::import`, so hash
//! dedupe, validation and parsing stay in one place.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use ueberneon_material::MaterialService;
use ueberneon_providers::{MaterialCandidate, MaterialSearchQuery};

/// What a provider search produced.
#[derive(Debug, Clone, Default)]
pub struct MaterialSearch {
    pub candidates: Vec<MaterialCandidate>,
    /// One line per source that failed, so the UI can tell "no such book" from
    /// "Project Gutenberg is down".
    pub warnings: Vec<String>,
}

impl MaterialSearch {
    pub fn summary(&self, query: &str) -> String {
        if self.candidates.is_empty() {
            if self.warnings.is_empty() {
                format!("「{query}」没有找到开放材料")
            } else {
                format!("「{query}」没有结果（{}）", self.warnings.join("；"))
            }
        } else if self.warnings.is_empty() {
            format!("「{query}」找到 {} 份开放材料", self.candidates.len())
        } else {
            format!(
                "「{query}」找到 {} 份开放材料（{}）",
                self.candidates.len(),
                self.warnings.join("；")
            )
        }
    }
}

/// Search every default provider concurrently. A provider that fails is skipped
/// rather than failing the whole search — a down source must not hide the rest,
/// but the failure is reported instead of vanishing into an empty list.
pub async fn search_materials(query: &str, limit: usize) -> MaterialSearch {
    let q = MaterialSearchQuery::new(query).with_limit(limit.max(1));
    let mut out = MaterialSearch::default();
    for (provider, result) in ueberneon_providers::search_default_reporting(&q).await {
        match result {
            Ok(mut hits) => out.candidates.append(&mut hits),
            Err(e) => out.warnings.push(format!("{provider} 不可用：{e}")),
        }
    }
    out
}

/// What came back from a download-and-import.
#[derive(Debug, Clone)]
pub struct ImportedMaterial {
    pub material_id: String,
    pub title: String,
    /// True when the file was already imported (deduped by content hash).
    pub reused: bool,
}

/// Download a candidate and import it into Material Space.
///
/// Bytes go to a temp file first, then through `MaterialService::import`, which
/// dedupes by content hash and validates the PDF before writing any rows. The
/// temp file is removed afterwards; the original lives in the workspace.
///
/// The file write and the parse run on a blocking pool. `import` is a full
/// PDFium pass over every page — seconds for a real textbook — and running that
/// directly inside an `async fn` stalls the runtime that is supposed to be
/// driving the network I/O.
pub async fn download_and_import(
    service: &MaterialService,
    candidate: &MaterialCandidate,
) -> Result<ImportedMaterial> {
    let acquired = ueberneon_providers::acquire_candidate(candidate, None).await?;

    // The provider's file name is untrusted input (it may carry `/`, `..` or
    // arbitrary length) and must never decide where we write. Only its
    // extension is kept — `import` sniffs it to decide what the file is — and
    // the rest of the name is generated locally.
    let path: PathBuf = std::env::temp_dir().join(temp_file_name(&acquired.file_name));
    let bytes = acquired.bytes;
    let title = acquired.title.clone();
    let import_title = title.clone();

    let service = service.clone();
    let report = tokio::task::spawn_blocking(move || {
        std::fs::write(&path, &bytes)
            .with_context(|| format!("写入临时文件失败: {}", path.display()))?;
        let report = service.import_titled(&path, Some(&import_title));
        // The original now lives in the workspace; the temp copy is disposable.
        let _ = std::fs::remove_file(&path);
        report
    })
    .await
    .map_err(|e| anyhow::anyhow!("导入线程异常: {e}"))?
    .with_context(|| format!("导入《{title}》失败"))?;

    Ok(ImportedMaterial {
        material_id: report.material.id,
        title: report.material.title,
        reused: report.reused,
    })
}

/// A safe temp-file name that keeps only the extension of `original`.
///
/// `original` comes from a remote provider: taking its last path component is
/// not enough (`..` is a component), so the stem is discarded entirely and only
/// ASCII-alphanumeric extension characters are kept.
fn temp_file_name(original: &str) -> String {
    let ext: String = original
        .rsplit('.')
        .next()
        .filter(|e| *e != original)
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let stem = ueberneon_storage::Store::next_id("download");
    if ext.is_empty() {
        stem
    } else {
        format!("{stem}.{}", ext.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The temp-file round trip is the only part testable without a network:
    /// `acquire` is exercised through provider tests; here we just make sure the
    /// download-and-import helper types line up.
    /// The provider decides the file name, so it must never decide the path.
    #[test]
    fn temp_file_names_are_generated_locally() {
        for hostile in [
            "../../etc/passwd",
            "/etc/passwd",
            "a/b.pdf",
            "..",
            ".hidden",
            "no-extension",
            "file.",
        ] {
            let name = temp_file_name(hostile);
            assert!(!name.is_empty(), "empty temp name for {hostile:?}");
            assert!(
                !name.contains('/') && !name.contains('\\'),
                "{hostile:?} produced a path separator: {name}"
            );
            assert_ne!(name, ".");
            assert_ne!(name, "..");
            assert_eq!(
                std::path::Path::new(&name).components().count(),
                1,
                "{hostile:?} produced a multi-component name: {name}"
            );
        }

        // Only the extension survives, and only its alphanumeric characters.
        assert!(temp_file_name("84.txt.utf-8").ends_with(".utf8"));
        assert!(temp_file_name("book.pdf").ends_with(".pdf"));
        assert!(!temp_file_name("book.p/d?f").contains('/'));
    }

    /// "Nothing found" and "that source is down" are different answers and the
    /// status line must not merge them.
    #[test]
    fn a_failed_provider_is_reported_not_hidden() {
        let empty = MaterialSearch::default();
        assert_eq!(empty.summary("线性代数"), "「线性代数」没有找到开放材料");

        let broken = MaterialSearch {
            candidates: Vec::new(),
            warnings: vec!["gutenberg 不可用：网络错误：timeout".into()],
        };
        let text = broken.summary("线性代数");
        assert!(text.contains("gutenberg 不可用"), "{text}");
        assert!(!text.contains("没有找到开放材料"), "{text}");

        let partial = MaterialSearch {
            candidates: vec![MaterialCandidate {
                provider: "openstax".into(),
                id: "college-algebra-2e".into(),
                title: "College Algebra 2e".into(),
                authors: Vec::new(),
                subjects: Vec::new(),
                languages: Vec::new(),
                description: None,
                license: Some("OpenStax (Creative Commons)".into()),
                download_url: None,
                page_url: None,
                formats: Vec::new(),
            }],
            warnings: vec!["gutenberg 不可用：网络错误：timeout".into()],
        };
        let text = partial.summary("algebra");
        assert!(text.contains("1 份"), "{text}");
        assert!(text.contains("gutenberg 不可用"), "{text}");
    }

    #[test]
    fn search_query_respects_the_limit() {
        let q = MaterialSearchQuery::new("线性代数").with_limit(3);
        assert_eq!(q.limit, 3);
        assert_eq!(q.query, "线性代数");
    }
}
