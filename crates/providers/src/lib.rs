//! Legal material sources: public domain + open license.
//!
//! Design contract (from the Learning Space product doc, §5):
//!
//! * **Discovery is unrestricted** — the Agent may recommend any title it can
//!   find. `search` / `get_metadata` therefore have no gate.
//! * **Acquisition is gated** — `acquire` only works for sources the user has a
//!   right to download. The providers shipped here (Project Gutenberg and
//!   OpenStax) are entirely public domain or openly licensed, so everything
//!   they return is legal to fetch.
//! * Providers return bytes, not file paths; the caller writes them to a temp
//!   file and reuses the existing `MaterialService::import` funnel, so import
//!   stays the single, auditable entry point into Material Space.
//!
//! Not here: Z-Library, Sci-Hub, LibGen, captcha bypass, DRM stripping, or any
//! user-auth/paywalled source.

pub mod gutenberg;
pub mod openstax;
pub mod provider;
pub mod types;
pub mod websearch;

use std::sync::Arc;

pub use gutenberg::GutenbergProvider;
pub use openstax::OpenStaxProvider;
pub use provider::{MaterialProvider, ProviderError};
pub use types::{
    AcquiredMaterial, MaterialCandidate, MaterialFormat, MaterialMetadata, MaterialSearchQuery,
};
pub use websearch::{FetchedPage, WebHit, WebSearchProvider};

/// The providers available out of the box. Order is presentation order.
pub fn default_providers() -> Vec<Arc<dyn MaterialProvider>> {
    vec![
        Arc::new(OpenStaxProvider::new()),
        Arc::new(GutenbergProvider::new()),
    ]
}

/// Resolve a provider by its `name()` — the value stored on every candidate.
pub fn resolve_provider(name: &str) -> Option<Arc<dyn MaterialProvider>> {
    default_providers().into_iter().find(|p| p.name() == name)
}

/// Download a candidate by resolving its provider and calling `acquire`.
///
/// This is the one gated step: it only succeeds for sources the user has a
/// right to download (public domain / open license).
pub async fn acquire_candidate(
    candidate: &MaterialCandidate,
    format: Option<&str>,
) -> Result<AcquiredMaterial, ProviderError> {
    let provider = resolve_provider(&candidate.provider)
        .ok_or_else(|| ProviderError::NotFound(format!("未知来源：{}", candidate.provider)))?;
    provider.acquire(&candidate.id, format).await
}

/// Run a query against every provider concurrently, preserving per-provider
/// results so the caller can show *where* each candidate came from (and whether
/// it failed).
pub async fn search_all(
    providers: &[Arc<dyn MaterialProvider>],
    query: &MaterialSearchQuery,
) -> Vec<(String, Result<Vec<MaterialCandidate>, ProviderError>)> {
    futures::future::join_all(providers.iter().map(|p| {
        let name = p.name().to_string();
        async move {
            let result = p.search(query).await;
            (name, result)
        }
    }))
    .await
}

/// Convenience: search the default providers and flatten the hits.
///
/// Failures are dropped — use [`search_all`] (or
/// [`search_default_reporting`]) when the caller needs to tell "nothing found"
/// apart from "that source is down".
pub async fn search_default(query: &MaterialSearchQuery) -> Vec<MaterialCandidate> {
    search_default_reporting(query)
        .await
        .into_iter()
        .flat_map(|(_, result)| result.unwrap_or_default())
        .collect()
}

/// Search the default providers, keeping each source's own result.
pub async fn search_default_reporting(
    query: &MaterialSearchQuery,
) -> Vec<(String, Result<Vec<MaterialCandidate>, ProviderError>)> {
    search_all(&default_providers(), query).await
}

/// 取一份网页的正文与**重定向之后**的地址。
///
/// 只给界面上的「从网址导入」用：URL 是用户自己敲的，不像 Agent 那样可能被模型
/// 诱导去访问内网，所以这里不做 `WebFetch` 的私网拦截。
pub async fn fetch_page(url: &str) -> Result<(Vec<u8>, String), String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("网址要以 http:// 或 https:// 开头".into());
    }
    let response = reqwest::Client::builder()
        .user_agent("UeberNeon/0.1 (+local-first reader)")
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("准备请求失败: {e}"))?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("抓取失败：HTTP {}", response.status()));
    }
    let final_url = response.url().to_string();
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("读取正文失败: {e}"))?;
    Ok((bytes.to_vec(), final_url))
}
