//! "GET 一个 URL，拿到网页" —— 所有网页来源共用的那一小段。
//!
//! 只做三件事：下载（带上限）、记下**重定向之后的最终 URL**、把字节交出去。
//! 解析 HTML 不在这里：那是材料层的事（`ueberneon_material::HtmlParser`）。

use crate::provider::{MAX_DOWNLOAD_BYTES, ProviderError, download_bytes_limited, http_client};

/// 抓回来的一页。
#[derive(Debug, Clone)]
pub struct FetchedPage {
    /// **重定向之后**的最终地址。存进 `SourceLocator::Html.url` 的必须是它：
    /// 搜索结果里给的常常是短链或地区跳转，真正的原文在那个地址上。
    pub final_url: String,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

impl FetchedPage {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).to_string()
    }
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
    let client = http_client();
    let response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(ProviderError::Http {
            status: response.status().as_u16(),
            url: url.to_string(),
        });
    }
    let final_url = response.url().to_string();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_string());

    // 先看声明长度：太小的地方不必先缓冲再判断。
    if let Some(len) = response.content_length() {
        if len > MAX_DOWNLOAD_BYTES {
            return Err(ProviderError::TooLarge(format!(
                "{url}：声明 {len} 字节，超过上限 {MAX_DOWNLOAD_BYTES}"
            )));
        }
    }
    let bytes = response.bytes().await?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(ProviderError::TooLarge(format!(
            "{url}：实际 {} 字节，超过上限 {MAX_DOWNLOAD_BYTES}",
            bytes.len()
        )));
    }
    Ok(FetchedPage {
        final_url,
        content_type,
        bytes: bytes.to_vec(),
    })
}

/// 同一份实现的下限用法：只想知道"这个 URL 能不能取"。
pub async fn probe(url: &str) -> Result<(), ProviderError> {
    let _ = download_bytes_limited(&http_client(), url, 64 * 1024).await?;
    Ok(())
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
