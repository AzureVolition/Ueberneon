//! "GET 一个 URL，拿到网页" —— 所有网页来源共用的那一小段。
//!
//! 只做三件事：下载（带上限、流式检查）、记下**重定向之后的最终 URL**、把字节交出去。
//! 解析 HTML 不在这里：那是材料层的事（`ueberneon_material::HtmlParser`）。
//!
//! 下载与上限检查复用 `provider::download_bytes_with_final_url`：同一份实现，
//! 不会出现「网页这条路忘了流式检查」的岔子。

use crate::provider::{
    MAX_DOWNLOAD_BYTES, ProviderError, download_bytes_with_final_url, http_client,
};

/// 抓回来的一页。
#[derive(Debug, Clone)]
pub struct FetchedPage {
    /// **重定向之后**的最终地址。存进 `SourceLocator::Html.url` 的必须是它：
    /// 搜索结果里给的常常是短链或地区跳转，真正的原文在那个地址上。
    pub final_url: String,
    pub bytes: Vec<u8>,
}

/// 抓一页。非 http(s)、非 2xx、超过 [`MAX_DOWNLOAD_BYTES`] 都报错——
/// **不截断后假装完整**。
pub async fn fetch_page(url: &str) -> Result<FetchedPage, ProviderError> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ProviderError::Config(format!(
            "只支持 http(s) 地址，收到：{url}"
        )));
    }
    let (final_url, bytes) =
        download_bytes_with_final_url(&http_client(), url, MAX_DOWNLOAD_BYTES).await?;
    Ok(FetchedPage { final_url, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_http_urls_are_refused_before_any_request() {
        let err = futures::executor::block_on(fetch_page("file:///etc/passwd"))
            .expect_err("非 http(s) 必须拒绝");
        assert!(matches!(err, ProviderError::Config(_)));
    }
}
