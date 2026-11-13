//! Brave Search：官方 JSON API，需要 token。
//!
//! 它返回的 `url` 就是可直接 GET 的真实地址（不需要像 DuckDuckGo 那样解跳转），
//! 代价是必须先去注册拿 `X-Subscription-Token`。没配 token 时**报错**，不静默换 provider。

use super::{WebHit, WebSearchProvider, clean_text};
use crate::provider::{ProviderError, http_client};

const ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";

pub struct BraveSearch;

impl BraveSearch {
    pub fn new() -> Self {
        Self
    }
}

impl Default for BraveSearch {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl WebSearchProvider for BraveSearch {
    fn name(&self) -> &'static str {
        "brave"
    }

    fn label(&self) -> &'static str {
        "Brave Search"
    }

    fn needs_token(&self) -> bool {
        true
    }

    async fn search(
        &self,
        token: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebHit>, ProviderError> {
        let token = token.map(str::trim).filter(|t| !t.is_empty());
        let Some(token) = token else {
            return Err(ProviderError::Config(
                "Brave Search 需要 token：先去设置里填一个".into(),
            ));
        };

        let response = http_client()
            .get(ENDPOINT)
            .query(&[
                ("q", query),
                ("count", &limit.clamp(1, 20).to_string()),
                ("result_filter", "web"),
            ])
            .header("X-Subscription-Token", token)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(ProviderError::Http {
                status: response.status().as_u16(),
                url: ENDPOINT.to_string(),
            });
        }
        let body: serde_json::Value = response.json().await?;
        Ok(parse_response(&body, limit))
    }
}

/// 把 API 的 JSON 解析成 hits。纯函数，夹具可测。
pub(crate) fn parse_response(body: &serde_json::Value, limit: usize) -> Vec<WebHit> {
    let Some(results) = body
        .get("web")
        .and_then(|w| w.get("results"))
        .and_then(|r| r.as_array())
    else {
        return Vec::new();
    };
    results
        .iter()
        .filter_map(|item| {
            let url = item.get("url")?.as_str()?.trim().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return None;
            }
            let title = item
                .get("title")
                .and_then(|t| t.as_str())
                .map(clean_text)
                .unwrap_or_default();
            if title.is_empty() {
                return None;
            }
            let snippet = item
                .get("description")
                .and_then(|d| d.as_str())
                .map(clean_text)
                .unwrap_or_default();
            Some(WebHit {
                title,
                url,
                snippet,
            })
        })
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_results_become_hits_with_real_urls() {
        let body: serde_json::Value = serde_json::from_str(
            r#"{
              "web": { "results": [
                {"title": "Linear map", "url": "https://en.wikipedia.org/wiki/Linear_map",
                 "description": "In linear algebra, a linear map is a mapping."},
                {"title": "", "url": "https://empty-title.example/", "description": "x"},
                {"title": "Broken", "url": "javascript:void(0)", "description": "x"}
              ]}
            }"#,
        )
        .unwrap();

        let hits = parse_response(&body, 10);
        assert_eq!(hits.len(), 1, "空标题与非 http(s) 链接必须被丢掉");
        assert_eq!(hits[0].url, "https://en.wikipedia.org/wiki/Linear_map");
        assert!(hits[0].snippet.contains("linear map"));
    }

    #[test]
    fn missing_web_section_is_empty_not_a_panic() {
        let body: serde_json::Value = serde_json::from_str(r#"{"query":"x"}"#).unwrap();
        assert!(parse_response(&body, 10).is_empty());
    }

    #[test]
    fn without_a_token_the_provider_refuses_instead_of_falling_back() {
        let provider = BraveSearch::new();
        let err = futures::executor::block_on(provider.search(None, "线性映射", 5))
            .expect_err("缺 token 必须报错");
        assert!(matches!(err, ProviderError::Config(_)));
        assert!(err.to_string().contains("token"));
    }
}
