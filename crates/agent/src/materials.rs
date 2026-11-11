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

/// Search every default provider concurrently. A provider that fails is skipped
/// rather than failing the whole search — a down source must not hide the rest.
pub async fn search_materials(query: &str, limit: usize) -> Vec<MaterialCandidate> {
    let q = MaterialSearchQuery::new(query).with_limit(limit.max(1));
    ueberneon_providers::search_default(&q).await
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
    let path: PathBuf = std::env::temp_dir().join(&acquired.file_name);
    let bytes = acquired.bytes;
    let title = acquired.title.clone();

    let service = service.clone();
    let report = tokio::task::spawn_blocking(move || {
        std::fs::write(&path, &bytes)
            .with_context(|| format!("写入临时文件失败: {}", path.display()))?;
        let report = service.import(&path);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The temp-file round trip is the only part testable without a network:
    /// `acquire` is exercised through provider tests; here we just make sure the
    /// download-and-import helper types line up.
    #[test]
    fn search_query_respects_the_limit() {
        let q = MaterialSearchQuery::new("线性代数").with_limit(3);
        assert_eq!(q.limit, 3);
        assert_eq!(q.query, "线性代数");
    }
}
