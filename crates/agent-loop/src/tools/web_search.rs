// web_search 工具 —— 用配置好的来源搜一次网页，把标题 / URL / 摘要交回去。
//
// 为什么需要它：老的工具集里只有 `web_fetch`（给定 URL 才能取内容），没有
// 「去哪找 URL」那一步。搜索来源与 token 由调用方注入（桌面端从
// `~/.ueberneon/web-search.json` 读，见设置页），工具本身不碰配置文件。
//
// 只读：搜索不改变任何本地状态，`#[tool(read_only)]` 让审批门直接放行。

use crate::agent::{GenericsTool, ToolContext, ToolResult};
use crate::permission::Decision;
use crate::tools::internal::common::checkable_tool::CheckableTool;
use schemars::JsonSchema;
use serde::Deserialize;
use ueberneon_macros::ToolMetaImpl;
use ueberneon_providers::websearch;

/// WebSearch — 搜一次网页，返回若干条结果的标题、URL 与摘要。
///
/// 结果依赖用户配置的搜索来源（Wikipedia / DuckDuckGo / Brave）。
/// 要读正文就接着对某条结果的 URL 调 `WebFetch`。
#[derive(ToolMetaImpl)]
#[tool(read_only)]
#[tool(argType = WebSearchParams)]
pub struct WebSearch {
    /// 来源稳定短名（`wikipedia` / `duckduckgo` / `brave`）。
    provider: String,
    /// Brave 要它，其余不用。
    token: Option<String>,
}

/// web_search 的输入参数。
#[derive(Debug, Deserialize, JsonSchema)]
#[allow(dead_code)]
pub struct WebSearchParams {
    /// 要搜的内容，自然语言即可。
    #[schemars(description = "What to search for; natural language is fine")]
    query: String,
    /// 最多几条，1..=20，默认 10。
    #[schemars(description = "How many results to return, 1-20 (default 10)")]
    limit: Option<usize>,
}

impl WebSearch {
    pub fn new(provider: impl Into<String>, token: Option<String>) -> Self {
        Self {
            provider: provider.into(),
            token,
        }
    }

    /// 没给来源时用默认来源（零配置可用）。
    pub fn defaults() -> Self {
        Self::new(websearch::default_provider_name(), None)
    }

    pub fn provider_name(&self) -> &str {
        &self.provider
    }

    async fn do_execute(&self, args: &WebSearchParams) -> Result<ToolResult, String> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err("WebSearch: query 是空的".to_string());
        }
        let limit = args.limit.unwrap_or(10).clamp(1, 20);
        let hits = websearch::search(&self.provider, self.token.as_deref(), query, limit)
            .await
            .map_err(|e| format!("WebSearch: {e}"))?;

        let results: Vec<serde_json::Value> = hits
            .iter()
            .map(|hit| {
                serde_json::json!({
                    "title": hit.title,
                    "url": hit.url,
                    "snippet": hit.snippet,
                })
            })
            .collect();
        let payload = serde_json::json!({
            "provider": self.provider,
            "results": results,
            "note": if results.is_empty() {
                "没有结果：换个说法，或在设置里换个搜索来源"
            } else {
                ""
            },
        });
        serde_json::to_string_pretty(&payload)
            .map(ToolResult::ok)
            .map_err(|e| format!("WebSearch: 序列化结果失败: {e}"))
    }
}

#[async_trait::async_trait]
impl GenericsTool for WebSearch {
    async fn generics_execute(
        &self,
        _ctx: &ToolContext,
        args: &WebSearchParams,
    ) -> Result<ToolResult, String> {
        self.do_execute(args).await
    }
}

#[async_trait::async_trait]
impl CheckableTool for WebSearch {
    fn check(&self, _ctx: &ToolContext, _args: &serde_json::Value) -> Decision {
        // 只读：搜一次不改任何本地状态。
        Decision::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{ActionMode, Tool as _};

    fn test_ctx() -> ToolContext {
        ToolContext {
            call_id: "test".into(),
            plan_mode: ActionMode::Regular,
            handler: crate::agent::AgentHandler::default(),
            progress: None,
            main_conversation_id: String::new(),
            project_id: None,
            cancel_token: None,
        }
    }

    #[test]
    fn the_tool_is_read_only_and_named_web_search() {
        use llm::tool::ToolMeta as _;
        let tool = WebSearch::defaults();
        assert_eq!(
            tool.name(),
            "WebSearch",
            "老工具集用结构体名当工具名（WebFetch / Bash）"
        );
        assert!(tool.read_only(), "搜索不改变本地状态");
        assert!(!tool.description().is_empty(), "模型要靠说明决定何时用");
    }

    #[test]
    fn the_schema_asks_for_a_query_and_optional_limit() {
        use llm::tool::ToolMeta as _;
        let schema = WebSearch::defaults().schema();
        let text = schema.to_string();
        assert!(text.contains("query"), "{text}");
        assert!(text.contains("limit"), "{text}");
        assert!(text.contains("required"), "query 必须是必填：{text}");
    }

    #[tokio::test]
    async fn an_empty_query_is_refused_before_any_request() {
        let tool = WebSearch::defaults();
        let err = tool
            .execute(&test_ctx(), &serde_json::json!({ "query": "   " }))
            .await
            .expect_err("空查询必须拒绝");
        assert!(err.contains("query"), "{err}");
    }

    #[test]
    fn a_missing_query_argument_is_reported() {
        let tool = WebSearch::defaults();
        let err = futures::executor::block_on(tool.execute(&test_ctx(), &serde_json::json!({})))
            .expect_err("缺参数必须报错");
        assert!(err.contains("invalid arguments"), "{err}");
    }

    /// 真连一次（`cargo test -p ueberneon web_search -- --ignored`）。
    /// 夹具测试证明不了「默认来源此刻能用」——DuckDuckGo 曾被整页反爬挡掉。
    #[tokio::test]
    #[ignore = "需要网络"]
    async fn the_default_source_answers_a_query() {
        let tool = WebSearch::defaults();
        let result = tool
            .execute(&test_ctx(), &serde_json::json!({ "query": "vector space" }))
            .await
            .expect("默认来源应当可用");
        assert!(result.output.contains("\"results\""), "{}", result.output);
        assert!(
            !result.output.contains("\"error\""),
            "默认来源此刻应当可用：{}",
            result.output
        );
    }
}
