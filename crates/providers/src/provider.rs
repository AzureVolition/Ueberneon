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
    /// The download exceeded [`MAX_DOWNLOAD_BYTES`].
    TooLarge(String),
    /// 调用方还没配好（缺 token、缺端点之类）。**不是网络问题**，重试没用。
    Config(String),
    /// 来源拒绝了这次请求：反爬挑战页（DuckDuckGo 的 HTTP 202）、地区限制之类。
    /// 换一个来源有用，重试同一个来源短期内没用。
    Blocked(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::NotDownloadable(m) => write!(f, "不可下载：{m}"),
            ProviderError::NotFound(m) => write!(f, "未找到：{m}"),
            ProviderError::Http { status, url } => write!(f, "HTTP {status}: {url}"),
            ProviderError::Network(m) => write!(f, "网络错误：{m}"),
            ProviderError::Parse(m) => write!(f, "响应解析失败：{m}"),
            ProviderError::TooLarge(m) => write!(f, "文件过大：{m}"),
            ProviderError::Config(m) => write!(f, "配置不完整：{m}"),
            ProviderError::Blocked(m) => write!(f, "来源拒绝了请求：{m}"),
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

// ── HTTP helpers ──────────────────────────────────────────────────────────

/// Upper bound for one downloaded file.
///
/// A college textbook PDF is tens of megabytes. Anything past this is either a
/// misconfigured provider or a hostile endpoint, and buffering it into a
/// `Vec<u8>` would simply be an OOM — so the download is cut off instead.
pub const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// The client every provider shares.
///
/// `reqwest::Client::new()` has a 30 s total timeout, which a large PDF on a
/// slow link will blow through; the connect phase still gets a short leash so a
/// dead host fails fast.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("ueberneon/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .unwrap_or_default()
}

/// GET a URL into memory, refusing to buffer more than [`MAX_DOWNLOAD_BYTES`].
///
/// Streams chunk by chunk instead of `Response::bytes()` so the limit is
/// enforced *while* downloading: a hostile server cannot make us allocate the
/// whole payload before we get to check it.
pub(crate) async fn download_bytes(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<u8>, ProviderError> {
    download_bytes_limited(client, url, MAX_DOWNLOAD_BYTES).await
}

/// [`download_bytes`] with an explicit budget (tests use a small one).
pub(crate) async fn download_bytes_limited(
    client: &reqwest::Client,
    url: &str,
    limit: u64,
) -> Result<Vec<u8>, ProviderError> {
    Ok(download_bytes_with_final_url(client, url, limit).await?.1)
}

/// 同 [`download_bytes_limited`]，但把**重定向之后的最终地址**一起交出来。
///
/// 网页快照必须记最终地址：搜索结果是短链或地区跳转，存原地址会让「跳回原文」
/// 落到别的地方。流式检查上限的逻辑只有这一份——两处各写一遍就会有一处忘记。
pub(crate) async fn download_bytes_with_final_url(
    client: &reqwest::Client,
    url: &str,
    limit: u64,
) -> Result<(String, Vec<u8>), ProviderError> {
    let mut resp = client.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(ProviderError::Http {
            status: status.as_u16(),
            url: url.to_string(),
        });
    }
    let final_url = resp.url().to_string();
    if let Some(len) = resp.content_length()
        && len > limit
    {
        return Err(ProviderError::TooLarge(format!(
            "{url}：声明大小 {len} 字节，超过上限 {limit}"
        )));
    }

    let mut out: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if out.len() as u64 + chunk.len() as u64 > limit {
            return Err(ProviderError::TooLarge(format!(
                "{url}：下载超过上限 {limit} 字节，已中止"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok((final_url, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-shot HTTP server: replies with `response` to the first request.
    ///
    /// Hand-rolled with `std::net` so the download limit can be tested without
    /// pulling in a test-server dependency or reaching the network.
    fn serve_once(response: Vec<u8>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                use std::io::{Read, Write};
                // Read the request head so the client does not see a reset.
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });
        format!("http://{addr}/file")
    }

    fn body_response(body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[tokio::test]
    async fn download_stops_at_the_size_limit() {
        let url = serve_once(body_response(&[b'x'; 100]));
        let client = http_client();
        let err = download_bytes_limited(&client, &url, 10).await.unwrap_err();
        assert!(
            matches!(err, ProviderError::TooLarge(_)),
            "expected TooLarge, got {err:?}"
        );
    }

    /// Without a Content-Length the client cannot know the size up front, so the
    /// limit has to be enforced while streaming.
    #[tokio::test]
    async fn download_stops_at_the_limit_while_streaming() {
        let mut response = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
              Connection: close\r\n\r\n"
            .to_vec();
        response.extend_from_slice(&vec![b'y'; 4096]);
        let url = serve_once(response);
        let client = http_client();

        let err = download_bytes_limited(&client, &url, 64).await.unwrap_err();
        assert!(
            matches!(err, ProviderError::TooLarge(_)),
            "expected TooLarge, got {err:?}"
        );
    }

    #[tokio::test]
    async fn a_small_download_is_returned_whole() {
        let url = serve_once(body_response(b"hello"));
        let client = http_client();
        let bytes = download_bytes_limited(&client, &url, 64).await.unwrap();
        assert_eq!(bytes, b"hello");
    }
}
