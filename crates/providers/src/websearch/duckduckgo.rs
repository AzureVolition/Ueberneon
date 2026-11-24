//! DuckDuckGo：公开 HTML 端点，零配置可用。
//!
//! 两点必须清楚：
//! 1. 它**不是官方 API**，页面结构一变就解析不出来。所以"解析不出结果"必须报
//!    [`ProviderError::Parse`]，不能返回空列表让人以为"网上没有"。
//! 2. 它给的是**跳转链接**（`//duckduckgo.com/l/?uddg=<percent-encoded>`），
//!    要在这一层解成真实 URL——调用方拿到的 `url` 必须能直接 GET。

use scraper::{Html, Selector};

use super::{WebHit, WebSearchProvider, clean_text, percent_decode};
use crate::provider::{ProviderError, http_client};

const ENDPOINT: &str = "https://html.duckduckgo.com/html/";

pub struct DuckDuckGo;

impl DuckDuckGo {
    pub fn new() -> Self {
        Self
    }
}

impl Default for DuckDuckGo {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl WebSearchProvider for DuckDuckGo {
    fn name(&self) -> &'static str {
        "duckduckgo"
    }

    fn label(&self) -> &'static str {
        "DuckDuckGo"
    }

    fn needs_token(&self) -> bool {
        false
    }

    async fn search(
        &self,
        _token: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebHit>, ProviderError> {
        let response = http_client()
            .get(ENDPOINT)
            .query(&[("q", query)])
            .header(reqwest::header::USER_AGENT, "ueberneon/0.1")
            .send()
            .await?;
        // 202 = 反爬挑战页。这不是「没搜到」，也不是解析失败：换来源才有用。
        if response.status().as_u16() == 202 {
            return Err(ProviderError::Blocked(
                "DuckDuckGo 返回了反爬挑战页（HTTP 202）：换一个搜索来源（Wikipedia 或 Brave）"
                    .into(),
            ));
        }
        if !response.status().is_success() {
            return Err(ProviderError::Http {
                status: response.status().as_u16(),
                url: ENDPOINT.to_string(),
            });
        }
        let body = response.text().await?;
        if body.contains("anomaly-modal") || body.contains("challenge-form") {
            return Err(ProviderError::Blocked(
                "DuckDuckGo 要人机验证：换一个搜索来源（Wikipedia 或 Brave）".into(),
            ));
        }
        results_or_error(&body, limit)
    }
}

/// 空结果的两条路必须分开：**真没搜到**是 `Ok(vec![])`（界面说「没有结果」），
/// **页面结构变了**是 `Err(Parse)`（界面说「端点可能变了」）。混成一个，
/// 端点挂了会显示成「网上没有这个东西」。
pub(crate) fn results_or_error(body: &str, limit: usize) -> Result<Vec<WebHit>, ProviderError> {
    let hits = parse_results(body);
    if hits.is_empty() {
        if says_no_results(body) {
            return Ok(Vec::new());
        }
        return Err(ProviderError::Parse(
            "DuckDuckGo 没有返回可解析的结果（端点结构可能变了）".into(),
        ));
    }
    Ok(hits.into_iter().take(limit).collect())
}

/// 端点在「确实没搜到」时会给出的字面标记。
fn says_no_results(body: &str) -> bool {
    let lowered = body.to_lowercase();
    lowered.contains("no results") || lowered.contains("no-results") || body.contains("没有找到")
}

/// 把结果页解析成 hits。纯函数，夹具可测。
pub(crate) fn parse_results(html: &str) -> Vec<WebHit> {
    let document = Html::parse_document(html);
    let Ok(result_sel) = Selector::parse("div.result") else {
        return Vec::new();
    };
    let Ok(link_sel) = Selector::parse("a.result__a") else {
        return Vec::new();
    };
    let Ok(snippet_sel) = Selector::parse(".result__snippet") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for node in document.select(&result_sel) {
        // 广告块也带 result class，但它多一个 result--ad。
        let classes = node.value().attr("class").unwrap_or("");
        if classes.contains("result--ad") {
            continue;
        }
        let Some(link) = node.select(&link_sel).next() else {
            continue;
        };
        let Some(url) = link.value().attr("href").and_then(unwrap_redirect) else {
            continue;
        };
        let title = clean_text(&link.text().collect::<String>());
        if title.is_empty() {
            continue;
        }
        let snippet = node
            .select(&snippet_sel)
            .next()
            .map(|s| clean_text(&s.text().collect::<String>()))
            .unwrap_or_default();
        out.push(WebHit {
            title,
            url,
            snippet,
        });
    }
    out
}

/// `//duckduckgo.com/l/?uddg=<encoded>` → 真实 URL。已经是 http(s) 的原样返回。
pub(crate) fn unwrap_redirect(href: &str) -> Option<String> {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    if let Some(pos) = href.find("uddg=") {
        let rest = &href[pos + "uddg=".len()..];
        let encoded = rest.split('&').next().unwrap_or(rest);
        let decoded = percent_decode(encoded);
        if decoded.starts_with("http://") || decoded.starts_with("https://") {
            return Some(decoded);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 端点还在但没搜到：空列表，不是错误。
    #[test]
    fn an_empty_but_well_formed_page_is_not_a_breakage() {
        let body = "<html><body><div class=\"no-results\">No results found for that query</div></body></html>";
        let hits = results_or_error(body, 10).expect("「没搜到」不是解析失败");
        assert!(hits.is_empty());
    }

    /// 结构变了（连结果容器都没有，也没有「没搜到」的标记）：必须报错，
    /// 否则「端点坏了」会显示成「网上没有」。
    #[test]
    fn a_page_we_cannot_read_is_an_error_not_an_empty_list() {
        let err = results_or_error("<html><body><p>something else</p></body></html>", 10)
            .expect_err("认不出的页面必须报错");
        assert!(matches!(err, ProviderError::Parse(_)), "{err:?}");
    }

    const FIXTURE: &str = r#"
    <html><body>
      <div class="result results_links results_links_deep web-result">
        <div class="links_main links_deep result__body">
          <h2 class="result__title">
            <a rel="nofollow" class="result__a"
               href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FLinear_map&amp;rut=abc">
               Linear map - Wikipedia
            </a>
          </h2>
          <a class="result__snippet" href="x">In <b>linear algebra</b>, a linear map is a mapping V &amp;rarr; W.</a>
        </div>
      </div>
      <div class="result result--ad">
        <a class="result__a" href="https://ads.example.com/">Buy something</a>
      </div>
    </body></html>
    "#;

    #[test]
    fn redirect_links_are_unwrapped_into_real_urls() {
        let hits = parse_results(FIXTURE);
        assert_eq!(hits.len(), 1, "广告块必须被跳过");
        assert_eq!(hits[0].url, "https://en.wikipedia.org/wiki/Linear_map");
        assert_eq!(hits[0].title, "Linear map - Wikipedia");
        assert!(
            hits[0].snippet.contains("linear map"),
            "{:?}",
            hits[0].snippet
        );
    }

    #[test]
    fn plain_http_links_pass_through() {
        assert_eq!(
            unwrap_redirect("https://example.com/a").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(unwrap_redirect("/l/?uddg=nonsense"), None);
        assert_eq!(unwrap_redirect("#anchor"), None);
    }

    #[test]
    fn an_unrecognized_page_yields_no_hits() {
        assert!(parse_results("<html><body><p>nope</p></body></html>").is_empty());
    }
}
