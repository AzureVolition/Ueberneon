//! The network-layer contract: discover metadata freely, download only what is
//! legal (public domain or open license).

use std::fmt;

use crate::types::{AcquiredMaterial, MaterialCandidate, MaterialMetadata, MaterialSearchQuery};

#[async_trait::async_trait]
pub trait MaterialProvider: Send + Sync {
    /// Stable short name, also stored in `MaterialCandidate::provider`.
    fn name(&self) -> &'static str;

    /// Discovery is **unrestricted**: a provider may surface any title it can
    /// find. Downloading is the gated step, not listing.
    async fn search(
        &self,
        query: &MaterialSearchQuery,
    ) -> Result<Vec<MaterialCandidate>, ProviderError>;

    /// Metadata for one item: authors, formats, license, page link.
    async fn get_metadata(&self, id: &str) -> Result<MaterialMetadata, ProviderError>;

    /// Download a file. Only public-domain / open-license sources are
    /// downloadable; providers enforce that here, not at the call site.
    ///
    /// `format` selects a mime type from `get_metadata().formats`; `None` means
    /// the provider's preferred format (for Gutenberg, UTF-8 plain text).
    async fn acquire(
        &self,
        id: &str,
        format: Option<&str>,
    ) -> Result<AcquiredMaterial, ProviderError>;
}

/// Why a provider call failed. Distinguishing "not downloadable" from "network
/// down" matters: the former is a permanent property of the source, the latter
/// is retryable.
#[derive(Debug)]
pub enum ProviderError {
    /// The item exists but there is no legal way to fetch it.
    NotDownloadable(String),
    /// The id does not resolve to anything.
    NotFound(String),
    /// Non-2xx HTTP status.
    Http { status: u16, url: String },
    /// Transport-level failure.
    Network(String),
    /// The payload did not match the expected shape.
    Parse(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::NotDownloadable(m) => write!(f, "不可下载：{m}"),
            ProviderError::NotFound(m) => write!(f, "未找到：{m}"),
            ProviderError::Http { status, url } => write!(f, "HTTP {status}: {url}"),
            ProviderError::Network(m) => write!(f, "网络错误：{m}"),
            ProviderError::Parse(m) => write!(f, "响应解析失败：{m}"),
        }
    }
}

impl std::error::Error for ProviderError {}

impl From<reqwest::Error> for ProviderError {
    fn from(e: reqwest::Error) -> Self {
        ProviderError::Network(e.to_string())
    }
}

impl From<serde_json::Error> for ProviderError {
    fn from(e: serde_json::Error) -> Self {
        ProviderError::Parse(e.to_string())
    }
}
