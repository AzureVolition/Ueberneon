//! 网页工具：Agent 能自己搜、自己取一页回来。
//!
//! 为什么是**工具**而不是界面上的按钮：「这个概念的依据在哪」属于 Agent 的活，
//! 用户要的是结论，不是一张让他手动勾段落的面板。（2026-11-13 用户拍板：
//! 原 A2 的「找依据」界面撤掉，只留工具。）
//!
//! 边界（`AGENTS.md` §2.1）：
//!
//! - `web_search` 只**读**网络，`read_only() == true`；
//! - `web_fetch` 会往材料库写一份 `web_snapshot` 材料（原件 + 派生段落），
//!   这是「取材料」，不是「写正式知识」——它不碰 `concepts` / `wiki_pages`。
//!   所以 `read_only() == false`，让循环知道它有副作用。
//!
//! 同步/异步（§2.5）：搜索与抓取要联网，只能是 async；落库那一步是同步的
//! `MaterialService`，就放在同一段 async 里顺序调用，不另起线程。

use std::sync::Arc;

use anyhow::{Result, anyhow};
use llm::tool::ToolMeta;
use ueberneon_material::MaterialService;
use ueberneon_providers::websearch::{self, WebHit};

/// 搜索工具名（模型看到的就是这个）。
pub const SEARCH_TOOL: &str = "web_search";
/// 抓取工具名。
pub const FETCH_TOOL: &str = "web_fetch";

/// 一次 `web_fetch` 最多把多少段交给模型。
///
/// 一页维基百科有上千段，全塞进上下文既贵又没用：前若干段足够判断「这份材料
/// 讲的是不是这件事」。截断时如实写进 `truncated` 与 `total_blocks`。
pub const FETCH_BLOCK_BUDGET: usize = 40;

/// 搜索要的配置。`provider` 是稳定短名（`wikipedia` / `duckduckgo` / `brave`）。
#[derive(Debug, Clone)]
pub struct WebToolConfig {
    pub provider: String,
    pub token: Option<String>,
}

impl Default for WebToolConfig {
    fn default() -> Self {
        Self {
            provider: websearch::default_provider_name().to_string(),
            token: None,
        }
    }
}

/// `web_search`：搜一次，返回标题 / URL / 摘要。
pub struct WebSearchTool {
    config: WebToolConfig,
}

impl WebSearchTool {
    pub fn new(config: WebToolConfig) -> Self {
        Self { config }
    }

    /// 真正干活的那一段。`limit` 由调用方（模型参数）给，在这里夹到 1..=20。
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<WebHit>, anyhow::Error> {
        let query = query.trim();
        if query.is_empty() {
            return Err(anyhow!("查询是空的"));
        }
        let hits = websearch::search(
            &self.config.provider,
            self.config.token.as_deref(),
            query,
            limit.clamp(1, 20),
        )
        .await
        .map_err(|e| anyhow!("{e}"))?;
        Ok(hits)
    }
}

impl ToolMeta for WebSearchTool {
    fn name(&self) -> &str {
        SEARCH_TOOL
    }

    fn description(&self) -> &str {
        "在网页上搜索一个主题，返回若干条结果的标题、URL 与摘要。\
         要读正文就接着调 web_fetch。结果依赖用户配置的搜索来源。"
    }

    fn schema(&self) -> serde_json::Value {
        serde_json::from_str(self.schema_str_str()).unwrap_or_default()
    }

    fn read_only(&self) -> bool {
        true
    }

    fn schema_str_str(&self) -> &str {
        r#"{
          "type": "object",
          "properties": {
            "query": { "type": "string", "description": "要搜的内容，可以是自然语言" },
            "limit": { "type": "integer", "minimum": 1, "maximum": 20, "description": "最多几条，默认 10" }
          },
          "required": ["query"]
        }"#
    }
}

/// `web_fetch`：抓一页，落成 `web_snapshot` 材料，返回段落（截断后）。
///
/// 落成材料而不是只回文本：材料是**证据的载体**，原件留在磁盘上，
/// 将来引用、跳转、重新解析都靠它。回给模型的只是派生段落的前若干段。
pub struct WebFetchTool {
    material: Arc<MaterialService>,
}

impl WebFetchTool {
    pub fn new(material: Arc<MaterialService>) -> Self {
        Self { material }
    }

    /// 抓 + 落库。返回给模型看的 JSON。
    pub async fn fetch(&self, url: &str) -> Result<serde_json::Value, anyhow::Error> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(anyhow!("只支持 http(s) 地址，收到：{url}"));
        }
        let page = websearch::fetch::fetch_page(url)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        // 解析不了就不留材料：`import_web_snapshot` 保证失败不写半成品。
        let report = self
            .material
            .import_web_snapshot(&page.bytes, &page.final_url, None)
            .map_err(|e| anyhow!("{e}"))?;
        let blocks = self
            .material
            .blocks(&report.material.id)
            .map_err(|e| anyhow!("{e}"))?;

        let total = blocks.len();
        let shown: Vec<serde_json::Value> = blocks
            .iter()
            .take(FETCH_BLOCK_BUDGET)
            .filter_map(|block| {
                let text = block.content.clone()?;
                Some(serde_json::json!({
                    "index": block.block_order + 1,
                    "block_id": block.id,
                    "type": block.block_type,
                    "text": text,
                }))
            })
            .collect();

        Ok(serde_json::json!({
            "material_id": report.material.id,
            "title": report.material.title,
            "url": page.final_url,
            "total_blocks": total,
            "truncated": total > shown.len(),
            "blocks": shown,
            "warnings": report.warnings,
        }))
    }
}

impl ToolMeta for WebFetchTool {
    fn name(&self) -> &str {
        FETCH_TOOL
    }

    fn description(&self) -> &str {
        "取回一个网页并保存为「网页快照」材料（原件留盘、正文按段落派生），\
         返回材料 id 与前若干段文字。同一页取第二次会复用已有材料。\
         它只往材料库加东西，不改正式知识。"
    }

    fn schema(&self) -> serde_json::Value {
        serde_json::from_str(self.schema_str_str()).unwrap_or_default()
    }

    fn read_only(&self) -> bool {
        false
    }

    fn schema_str_str(&self) -> &str {
        r#"{
          "type": "object",
          "properties": {
            "url": { "type": "string", "description": "要取的页面地址，必须 http(s)" }
          },
          "required": ["url"]
        }"#
    }
}

/// 给循环注册的工具清单（ReAct 循环把它的 `ToolSchema` 塞进 `Request.tools`）。
pub fn schemas(search: &WebSearchTool, fetch: &WebFetchTool) -> Vec<llm::ToolSchema> {
    [search as &dyn ToolMeta, fetch as &dyn ToolMeta]
        .into_iter()
        .map(|tool| llm::ToolSchema {
            name: tool.name().to_string(),
            description: tool.description().to_string(),
            parameters: tool.schema(),
        })
        .collect()
}

/// 工具调用的唯一入口：名字 + 参数 → 结果 JSON。
///
/// ReAct 循环（ticket `WE-C`）拿到 `Chunk::ToolCallComplete` 之后只调它，
/// 不必知道底下是搜索还是抓取。认不出的名字要报错，不能返回空对象——
/// 那样模型会以为工具「成功了但没内容」。
pub async fn call(
    search: &WebSearchTool,
    fetch: &WebFetchTool,
    name: &str,
    arguments: &serde_json::Value,
) -> Result<serde_json::Value, anyhow::Error> {
    match name {
        SEARCH_TOOL => {
            let query = arguments
                .get("query")
                .and_then(|q| q.as_str())
                .ok_or_else(|| anyhow!("web_search 需要 query 参数"))?;
            let limit = arguments
                .get("limit")
                .and_then(|l| l.as_u64())
                .map(|l| l as usize)
                .unwrap_or(10);
            let hits = search.search(query, limit).await?;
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
            Ok(serde_json::json!({
                "provider": search.config.provider,
                "results": results,
                "note": if results.is_empty() { "没有结果：换个说法，或换个搜索来源" } else { "" },
            }))
        }
        FETCH_TOOL => {
            let url = arguments
                .get("url")
                .and_then(|u| u.as_str())
                .ok_or_else(|| anyhow!("web_fetch 需要 url 参数"))?;
            fetch.fetch(url).await
        }
        other => Err(anyhow!("未知工具：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> (WebSearchTool, WebFetchTool, tempfile_dir::TempDir) {
        let dir = tempfile_dir::TempDir::new("agent-web");
        let workspace = ueberneon_storage::filesystem::Workspace::open(&dir.path).unwrap();
        let store = Arc::new(ueberneon_storage::Store::open(workspace).unwrap());
        let material = Arc::new(MaterialService::new(store));
        (
            WebSearchTool::new(WebToolConfig::default()),
            WebFetchTool::new(material),
            dir,
        )
    }

    /// 极简临时目录：只删自己建的那一层。
    mod tempfile_dir {
        pub struct TempDir {
            pub path: std::path::PathBuf,
        }
        impl TempDir {
            pub fn new(tag: &str) -> Self {
                let path = std::env::temp_dir().join(format!(
                    "ueberneon-{tag}-{}",
                    ueberneon_storage::Store::next_id("t")
                ));
                std::fs::create_dir_all(&path).unwrap();
                Self { path }
            }
        }
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    #[test]
    fn the_tools_are_named_and_declare_their_side_effects() {
        let (search, fetch, _dir) = tools();
        assert_eq!(search.name(), "web_search");
        assert!(search.read_only(), "搜索只读");
        assert_eq!(fetch.name(), "web_fetch");
        assert!(!fetch.read_only(), "抓取会往材料库写一份快照");
    }

    #[test]
    fn both_schemas_are_valid_json_with_their_required_fields() {
        let (search, fetch, _dir) = tools();
        let search_schema = search.schema();
        assert_eq!(search_schema["type"], "object");
        assert_eq!(search_schema["required"][0], "query");
        let fetch_schema = fetch.schema();
        assert_eq!(fetch_schema["required"][0], "url");

        let registered = schemas(&search, &fetch);
        let names: Vec<&str> = registered.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["web_search", "web_fetch"]);
        for schema in &registered {
            assert!(!schema.description.is_empty(), "每个工具都要有说明");
        }
    }

    #[test]
    fn an_unknown_tool_is_an_error_not_an_empty_object() {
        let (search, fetch, _dir) = tools();
        let err = futures::executor::block_on(call(
            &search,
            &fetch,
            "web_scrape",
            &serde_json::json!({}),
        ))
        .expect_err("未知工具必须报错");
        assert!(err.to_string().contains("未知工具"), "{err}");
    }

    #[test]
    fn missing_arguments_are_reported_per_tool() {
        let (search, fetch, _dir) = tools();
        let err =
            futures::executor::block_on(call(&search, &fetch, SEARCH_TOOL, &serde_json::json!({})))
                .expect_err("缺 query 必须报错");
        assert!(err.to_string().contains("query"), "{err}");

        let err =
            futures::executor::block_on(call(&search, &fetch, FETCH_TOOL, &serde_json::json!({})))
                .expect_err("缺 url 必须报错");
        assert!(err.to_string().contains("url"), "{err}");
    }

    /// 真连一次（`cargo test -- --ignored` 才跑）：搜 → 取第一条 → 落成材料。
    ///
    /// 全部夹具测试都证明不了「此刻默认来源能用」。DuckDuckGo 曾被反爬整页挡掉，
    /// 谁也没发现，就是因为缺这一条。
    #[test]
    #[ignore = "需要网络"]
    fn searching_then_fetching_lands_a_snapshot_material() {
        let (search, fetch, _dir) = tools();
        // reqwest 要 tokio 的 reactor：`futures::executor::block_on` 起不来，
        // 这个仓库里联网的测试都得自带 runtime（与桌面端的做法一致）。
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("起 runtime");
        let hits = runtime
            .block_on(search.search("vector space", 3))
            .expect("默认来源应当可用");
        assert!(!hits.is_empty(), "默认来源返回了空结果");

        let page = runtime
            .block_on(fetch.fetch(&hits[0].url))
            .expect("第一条应当抓得下来");
        assert!(
            page["material_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty()),
            "抓完要给出材料 id：{page}"
        );
        assert!(
            page["total_blocks"].as_u64().unwrap_or(0) > 0,
            "解析不到正文就不算通：{page}"
        );
        assert!(
            page["url"].as_str().is_some_and(|u| u.starts_with("http")),
            "locator 记的是最终地址：{page}"
        );
    }

    #[test]
    fn a_non_http_url_is_refused_without_touching_the_network() {
        let (_, fetch, _dir) = tools();
        let err = futures::executor::block_on(fetch.fetch("file:///etc/passwd"))
            .expect_err("file:// 必须拒绝");
        assert!(err.to_string().contains("http"), "{err}");
    }
}
