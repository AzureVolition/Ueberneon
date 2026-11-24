//! 网页搜索：按需为「一个概念」取一份依据。
//!
//! 与 `MaterialProvider` 同一套形状：**trait + 注册表**。加一个搜索 provider =
//! 新增一个实现了 [`WebSearchProvider`] 的文件 + 在 [`default_providers`] 里加一行，
//! 调用方（设置页、概念页、测试）一行都不用改。
//!
//! 契约只有一条，但很重要：**搜索结果必须带可直接 GET 的真实 URL**。
//! 有的 provider 返回的是跳转链接（DuckDuckGo 的 HTML 端点就是），
//! 它必须在自己内部解掉——调用方拿到的 `url` 一律是能直接下载的地址。

pub mod brave;
pub mod duckduckgo;
pub mod fetch;
pub mod wikipedia;

use std::sync::Arc;

use crate::provider::ProviderError;

pub use fetch::FetchedPage;

/// 一条搜索结果。`url` 必须是可以直接 `GET` 的真实地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// 搜索 provider 的统一接口。
#[async_trait::async_trait]
pub trait WebSearchProvider: Send + Sync {
    /// 稳定短名，存进配置文件、也是调用方选择 provider 的标识。
    fn name(&self) -> &'static str;

    /// 给人看的名字。
    fn label(&self) -> &'static str;

    /// 要不要 token。需要而没给时，`search` 必须返回
    /// [`ProviderError::Config`]，不能静默换 provider。
    fn needs_token(&self) -> bool;

    async fn search(
        &self,
        token: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<Vec<WebHit>, ProviderError>;
}

/// 开箱可用的搜索 provider。顺序即展示顺序，第一个是默认。
///
/// 默认是 **wikipedia**，不是 duckduckgo：后者的 HTML 端点不是官方 API，
/// 反爬一上就整页 202 挑战页，零配置用户一个结果都拿不到（2026-11 实测）。
/// 维基百科走 MediaWiki 公开 API，不要 token，也不会给挑战页——代价是只搜百科。
pub fn default_providers() -> Vec<Arc<dyn WebSearchProvider>> {
    vec![
        Arc::new(wikipedia::WikipediaSearch::new()),
        Arc::new(duckduckgo::DuckDuckGo::new()),
        Arc::new(brave::BraveSearch::new()),
    ]
}

/// 按 `name()` 取 provider（配置文件里存的就是这个名字）。
pub fn resolve(name: &str) -> Option<Arc<dyn WebSearchProvider>> {
    default_providers().into_iter().find(|p| p.name() == name)
}

/// 默认 provider 的名（没有配置时用它）。
pub fn default_provider_name() -> &'static str {
    "wikipedia"
}

/// 用指定 provider 搜一次。`name` 不认识时报错，不偷偷退回默认。
pub async fn search(
    name: &str,
    token: Option<&str>,
    query: &str,
    limit: usize,
) -> Result<Vec<WebHit>, ProviderError> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let provider =
        resolve(name).ok_or_else(|| ProviderError::Config(format!("未知的搜索来源：{name}")))?;
    provider.search(token, query, limit).await
}

/// 把 HTML 里的实体与空白收拾干净（标题、摘要用）。
pub(crate) fn clean_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => {
                let mut entity = String::new();
                while let Some(&next) = chars.peek() {
                    if next == ';' || entity.len() > 12 {
                        break;
                    }
                    entity.push(next);
                    chars.next();
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                }
                out.push_str(&decode_entity(&entity));
            }
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

fn decode_entity(entity: &str) -> String {
    match entity {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" | "#39" => "'".into(),
        "nbsp" => " ".into(),
        other => {
            if let Some(hex) = other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
            {
                if let Ok(n) = u32::from_str_radix(hex, 16) {
                    if let Some(c) = char::from_u32(n) {
                        return c.to_string();
                    }
                }
            }
            if let Some(dec) = other.strip_prefix('#') {
                if let Ok(n) = dec.parse::<u32>() {
                    if let Some(c) = char::from_u32(n) {
                        return c.to_string();
                    }
                }
            }
            // 不认识的实体原样保留，别吞内容。
            format!("&{other};")
        }
    }
}

/// 百分号解码。DuckDuckGo 的跳转链接里带 `uddg=<encoded url>`，需在自己内部解掉。
pub(crate) fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_and_whitespace_are_cleaned() {
        assert_eq!(clean_text("  a &amp; b\n\n  c "), "a & b c");
        assert_eq!(clean_text("&lt;tag&gt;"), "<tag>");
        assert_eq!(clean_text("&#65;&#x42;"), "AB");
        assert_eq!(clean_text("&unknown;"), "&unknown;");
    }

    #[test]
    fn percent_decoding_round_trips_a_url() {
        assert_eq!(
            percent_decode("https%3A%2F%2Fexample.com%2Fa%20b"),
            "https://example.com/a b"
        );
    }

    #[test]
    fn an_unknown_provider_is_an_error_not_a_silent_fallback() {
        let err = futures::executor::block_on(search("mojeek", None, "x", 5))
            .expect_err("未知 provider 必须报错");
        assert!(matches!(err, ProviderError::Config(_)));
    }

    #[test]
    fn the_registry_exposes_every_provider_with_a_stable_name() {
        let names: Vec<&str> = default_providers().iter().map(|p| p.name()).collect();
        assert_eq!(names, vec!["wikipedia", "duckduckgo", "brave"]);
        assert_eq!(default_provider_name(), names[0]);
        for name in names {
            assert!(resolve(name).is_some(), "{name} 必须能按名字取到");
        }
    }
}
