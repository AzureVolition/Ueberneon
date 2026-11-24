//! 工具注册表。路径与旧 App 同形（`tools::registry` / `tools::internal::common::checkable_tool`）。

pub mod registry;
pub mod web_fetch;
pub mod web_search;

pub mod internal {
    pub mod common {
        pub mod checkable_tool;
    }
}

/// 内部工具的编译时元信息。`#[derive(ToolMetaImpl)]` 会 `inventory::submit!` 一份。
pub struct InternalToolMeta {
    pub name: &'static str,
    pub description: &'static str,
    pub read_only: bool,
    pub schema: &'static std::sync::LazyLock<String>,
}

inventory::collect!(InternalToolMeta);

/// 本 crate 里的内置工具清单（`inventory` 按 crate 收集，别的 crate 只能通过这个拿）。
pub fn internal_tool_meta() -> Vec<&'static InternalToolMeta> {
    inventory::iter::<InternalToolMeta>().collect()
}

pub use internal::common::checkable_tool::CheckableTool;
pub use registry::Registry;
pub use web_fetch::WebFetch;
pub use web_search::WebSearch;

/// 注册网络工具（搜索 + 抓取）。两个都只读，不写正式知识。
///
/// 新桌面端的对话用它：别的工具（bash / 文件编辑 / 计划）不属于「知识工作台」。
pub fn register_web_tools(registry: &Registry, search: WebSearch) {
    registry.add(Box::new(search));
    registry.add(Box::new(WebFetch::new()));
}
