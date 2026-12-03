pub mod provider;
pub mod repair;
pub mod retry;
pub mod tool;

#[cfg(feature = "openai")]
pub mod openai;

#[cfg(feature = "openai")]
pub use openai::{OpenAiProvider, QwenCodingPlanProvider, list_models};
pub use provider::{
    Chunk, Message, Provider, ProviderError, Request, Role, ToolCall, ToolSchema, Usage,
};
pub use repair::sanitize_tool_pairing;
pub use retry::send_with_retry;

/// 按 provider kind 选择实现：
/// - `qwen-coding-plan`（阿里云百炼 Coding Plan / Token Plan，含自定义但指向其端点的
///   provider）→ `QwenCodingPlanProvider`；
/// - 其余（DeepSeek / OpenAI / MiniMax / 通用兼容端点）→ `OpenAiProvider`。
#[cfg(feature = "openai")]
pub fn build_openai_compatible_provider(
    kind: &str,
    name: String,
    base_url: String,
    model: String,
    api_key: String,
    effort: Option<String>,
    vision: bool,
    vision_detail: Option<String>,
) -> Result<Box<dyn Provider>, ProviderError> {
    if is_coding_plan(kind, &base_url) {
        Ok(Box::new(QwenCodingPlanProvider::new(
            name,
            base_url,
            model,
            api_key,
            vision,
            vision_detail,
        )?))
    } else {
        Ok(Box::new(OpenAiProvider::new(
            name,
            base_url,
            model,
            api_key,
            effort,
            vision,
            vision_detail,
        )?))
    }
}

/// 是否属于百炼 Coding Plan / Token Plan 端点（按 kind 或端点域名判断）。
/// Token Plan 的专有端点为 `token-plan.<region>.maas.aliyuncs.com/compatible-mode/v1`，
/// 自定义 provider 指向该域名时也会被路由到专用实现。
#[cfg(feature = "openai")]
fn is_coding_plan(kind: &str, base_url: &str) -> bool {
    kind == "qwen-coding-plan"
        || base_url.contains("coding.dashscope.aliyuncs.com")
        || base_url.contains("coding-intl.dashscope.aliyuncs.com")
        || base_url.contains("token-plan.")
}

#[cfg(all(test, feature = "openai"))]
mod tests {
    use super::is_coding_plan;

    #[test]
    fn routes_coding_plan_by_kind_or_endpoint() {
        assert!(is_coding_plan("qwen-coding-plan", "https://example.com/v1"));
        // Token Plan 专有端点（任意区域）
        assert!(is_coding_plan(
            "openai",
            "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"
        ));
        assert!(is_coding_plan(
            "openai",
            "https://token-plan.us-east-1.maas.aliyuncs.com/compatible-mode/v1"
        ));
        // Coding Plan 专用端点
        assert!(is_coding_plan(
            "openai",
            "https://coding.dashscope.aliyuncs.com/v1"
        ));
        assert!(is_coding_plan(
            "openai",
            "https://coding-intl.dashscope.aliyuncs.com/v1"
        ));
        // 通用端点不误判
        assert!(!is_coding_plan(
            "openai",
            "https://dashscope.aliyuncs.com/compatible-mode/v1"
        ));
        assert!(!is_coding_plan("openai", "https://api.deepseek.com"));
        assert!(!is_coding_plan("anthropic", "https://api.anthropic.com"));
    }
}
