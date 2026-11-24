//! Wikipedia：**真正的 API**，零配置、无 token。
//!
//! 为什么它值得一个位置（而不是只有 DuckDuckGo / Brave）：
//!
//! - DuckDuckGo 的 HTML 端点不是官方 API，反爬一上就整页 202 挑战页，
//!   零配置用户当场一个结果都拿不到（实测 2026-11，见 ticket `WE-A2-web-fetch.md`）；
//! - Brave 是官方 API，但要用户先去注册拿 token；
//! - MediaWiki 的 `list=search` 是公开 API，不需要 token，也不会因为 UA 就给你挑战页。
//!
//! 代价说清楚：它只搜维基百科，不是全网。要全网就配 Brave。
//!
//! 语言：查询里有中日韩字符就走 `zh.wikipedia.org`，否则 `en.wikipedia.org`。
//! 不做多语言并搜——那会把两套条目混进一个列表，人分不清。

use super::WebHit;
use super::WebSearchProvider;
use super::clean_text;
use crate::provider::{ProviderError, http_client};

const EN_API: &str = "https://en.wikipedia.org/w/api.php";
const ZH_API: &str = "https://zh.wikipedia.org/w/api.php";

pub struct WikipediaSearch;

impl WikipediaSearch {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WikipediaSearch {
    fn default() -> Self {
        Self::new()
    }
}

/// 查询里有中日韩统一表意文字 / 假名 / 谚文就走中文维基。
pub fn is_cjk_query(query: &str) -> bool {
    query.chars().any(|c| {
        matches!(c as u32,
            0x3040..=0x30FF      // 平假名 / 片假名
            | 0x3400..=0x4DBF    // 扩展 A
            | 0x4E00..=0x9FFF    // 基本区
            | 0xAC00..=0xD7AF    // 谚文
            | 0xF900..=0xFAFF    // 兼容表意
            | 0x20000..=0x2FA1F  // 扩展 B 及以后
        )
    })
}

fn api_for(query: &str) -> &'static str {
    if is_cjk_query(query) { ZH_API } else { EN_API }
}

#[async_trait::async_trait]
impl WebSearchProvider for WikipediaSearch {
    fn name(&self) -> &'static str {
        "wikipedia"
    }

    fn label(&self) -> &'static str {
        "Wikipedia"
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
        let endpoint = api_for(query);
        let response = http_client()
            .get(endpoint)
            .query(&[
                ("action", "query"),
                ("format", "json"),
                ("formatversion", "2"),
                ("list", "search"),
                ("srsearch", query),
                ("srlimit", &limit.clamp(1, 20).to_string()),
                ("srprop", "snippet"),
            ])
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(ProviderError::Http {
                status: response.status().as_u16(),
                url: endpoint.to_string(),
            });
        }
        let body: serde_json::Value = response.json().await?;
        parse_response(&body, endpoint, limit)
    }
}

/// 把 API 响应解析成 hits。纯函数，夹具可测。
///
/// 三条判定：
/// - 带 `error` → `Parse`（API 变了或被限制，不能装成「没结果」）；
/// - `query.search` 为空数组 → `Ok(vec![])`（真的没搜到）；
/// - 有结果 → 逐条转成 `WebHit`，`url` 用标题拼成可 GET 的条目地址。
pub(crate) fn parse_response(
    body: &serde_json::Value,
    endpoint: &str,
    limit: usize,
) -> Result<Vec<WebHit>, ProviderError> {
    if let Some(error) = body.get("error") {
        return Err(ProviderError::Parse(format!(
            "Wikipedia API 报错：{}",
            error
                .get("info")
                .and_then(|i| i.as_str())
                .unwrap_or("未知原因")
        )));
    }
    let Some(results) = body
        .get("query")
        .and_then(|q| q.get("search"))
        .and_then(|s| s.as_array())
    else {
        // 没有 search 字段：空结果时 MediaWiki 会给 `batchcomplete` + 空 query，
        // 也可能干脆省略 query。两种都当「没搜到」，不当错误。
        return Ok(Vec::new());
    };

    let site = if endpoint.contains("zh.wikipedia.org") {
        "https://zh.wikipedia.org/wiki/"
    } else {
        "https://en.wikipedia.org/wiki/"
    };

    let mut hits = Vec::new();
    for item in results {
        let Some(title) = item.get("title").and_then(|t| t.as_str()) else {
            continue;
        };
        let title = title.trim();
        if title.is_empty() {
            continue;
        }
        let snippet = item
            .get("snippet")
            .and_then(|s| s.as_str())
            .map(strip_tags)
            .map(|s| clean_text(&s))
            .unwrap_or_default();
        hits.push(WebHit {
            title: title.to_string(),
            url: format!("{site}{}", title.replace(' ', "_")),
            snippet,
        });
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}

/// 摘要是带 `<span class="searchmatch">` 的 HTML 片段；去掉标签、保留文字。
fn strip_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut inside = false;
    for ch in raw.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "batchcomplete": true,
      "query": {
        "searchinfo": { "totalhits": 13569 },
        "search": [
          {
            "ns": 0,
            "title": "Vector space",
            "pageid": 32370,
            "snippet": "In mathematics, a <span class=\"searchmatch\">vector</span> <span class=\"searchmatch\">space</span> &quot;is&quot; a set"
          },
          {
            "ns": 0,
            "title": "Normed vector space",
            "pageid": 21538,
            "snippet": "A normed vector space"
          }
        ]
      }
    }"#;

    #[test]
    fn results_become_hits_with_get_able_urls() {
        let body: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let hits = parse_response(&body, EN_API, 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Vector space");
        assert_eq!(hits[0].url, "https://en.wikipedia.org/wiki/Vector_space");
        assert!(
            !hits[0].snippet.contains('<'),
            "摘要不能带 HTML 标签：{}",
            hits[0].snippet
        );
        assert!(
            hits[0].snippet.contains("vector space"),
            "{}",
            hits[0].snippet
        );
        assert_eq!(
            hits[1].url, "https://en.wikipedia.org/wiki/Normed_vector_space",
            "标题里的空格要变成下划线"
        );
    }

    #[test]
    fn an_empty_search_is_not_an_error() {
        let body: serde_json::Value =
            serde_json::from_str(r#"{"batchcomplete": true, "query": {"search": []}}"#).unwrap();
        assert!(parse_response(&body, EN_API, 10).unwrap().is_empty());
        let bare: serde_json::Value = serde_json::from_str(r#"{"batchcomplete": true}"#).unwrap();
        assert!(parse_response(&bare, EN_API, 10).unwrap().is_empty());
    }

    #[test]
    fn an_api_error_is_reported_not_shown_as_no_results() {
        let body: serde_json::Value =
            serde_json::from_str(r#"{"error": {"code": "badvalue", "info": "参数不对"}}"#).unwrap();
        let err = parse_response(&body, EN_API, 10).expect_err("API 报错必须报错");
        assert!(matches!(err, ProviderError::Parse(_)), "{err:?}");
    }

    #[test]
    fn a_chinese_query_goes_to_the_chinese_wikipedia() {
        assert!(is_cjk_query("向量空间"));
        assert!(is_cjk_query("ベクトル空間"));
        assert!(!is_cjk_query("vector space"));
        assert!(api_for("向量空间").contains("zh.wikipedia.org"));
        assert!(api_for("vector space").contains("en.wikipedia.org"));
    }

    #[test]
    fn the_limit_is_respected() {
        let body: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(parse_response(&body, EN_API, 1).unwrap().len(), 1);
    }
}
