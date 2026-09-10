// ── 内置 Provider 预设 ──
//
// 在编译时嵌入常用 LLM 服务商模板。
// 每个预设不含 api_key —— 密钥由用户通过设置页面填写，存入 AppConfig JSON。

/// 单个 provider 预设
pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: &'static str, // "openai" | "anthropic"
    pub base_url: &'static str,
    pub models: &'static [&'static str],
    pub models_url: &'static str,
}

/// 返回所有内置 provider 预设列表
pub fn all_presets() -> &'static [ProviderPreset] {
    &PRESETS
}

static PRESETS: &[ProviderPreset] = &[
    // ── DeepSeek ──
    ProviderPreset {
        id: "deepseek",
        name: "DeepSeek",
        kind: "openai",
        base_url: "https://api.deepseek.com",
        models: &[],
        models_url: "",
    },
    // ── OpenAI ──
    ProviderPreset {
        id: "openai",
        name: "OpenAI",
        kind: "openai",
        base_url: "https://api.openai.com/v1",
        models: &[],
        models_url: "",
    },
    // ── Anthropic ──
    ProviderPreset {
        id: "anthropic",
        name: "Anthropic",
        kind: "anthropic",
        base_url: "https://api.anthropic.com",
        models: &[],
        models_url: "",
    },
    // ── Kimi CN ──
    ProviderPreset {
        id: "kimi-cn",
        name: "Kimi CN",
        kind: "openai",
        base_url: "https://api.moonshot.cn/v1",
        models: &[],
        models_url: "",
    },
    // ── Kimi Global ──
    ProviderPreset {
        id: "kimi-global",
        name: "Kimi Global",
        kind: "openai",
        base_url: "https://api.moonshot.ai/v1",
        models: &[],
        models_url: "",
    },
    // ── GLM CN ──
    ProviderPreset {
        id: "glm-cn",
        name: "GLM CN",
        kind: "openai",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        models: &["glm-5.2", "glm-5.1", "glm-5", "glm-4.7", "glm-4.7-flash"],
        models_url: "",
    },
    // ── Z.AI Global ──
    ProviderPreset {
        id: "zai-global",
        name: "Z.AI Global",
        kind: "openai",
        base_url: "https://api.z.ai/api/paas/v4",
        models: &["glm-5.2", "glm-5.1", "glm-5", "glm-4.7", "glm-4.7-flash"],
        models_url: "",
    },
    // ── MiniMax CN ──
    ProviderPreset {
        id: "minimax-cn",
        name: "MiniMax CN",
        kind: "openai",
        base_url: "https://api.minimaxi.com/v1",
        models: &["MiniMax-M3", "MiniMax-M2.7", "MiniMax-M2.7-highspeed"],
        models_url: "",
    },
    // ── Qwen CN ──
    ProviderPreset {
        id: "qwen-cn",
        name: "Qwen CN",
        kind: "openai",
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        models: &[
            "qwen3.7-plus",
            "qwen3.7-max",
            "qwen3.6-plus",
            "qwen3-coder-next",
        ],
        models_url: "",
    },
    // ── Qwen Coding Plan / Token Plan (阿里云百炼,CN) ──
    // 独立 provider 实现(llm::QwenCodingPlanProvider),按 kind 路由。
    // 国内专有端点为 token-plan.<region>.maas.aliyuncs.com/compatible-mode/v1
    // (北京:https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1),
    // 工具调用增量格式与通用 OpenAI 兼容端点不同(缺 id / index 漂移等)。
    ProviderPreset {
        id: "qwen-coding-plan",
        name: "Qwen Coding Plan (CN)",
        kind: "qwen-coding-plan",
        base_url: "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        models: &[
            "qwen3-coder-plus",
            "qwen3-coder-next",
            "qwen3.7-plus",
            "qwen3.6-plus",
            "qwen3.5-plus",
            "glm-5",
            "glm-4.7",
            "kimi-k2.5",
            "MiniMax-M2.5",
        ],
        models_url: "",
    },
    // ── Qwen Coding Plan (国际版) ──
    ProviderPreset {
        id: "qwen-coding-plan-intl",
        name: "Qwen Coding Plan (Global)",
        kind: "qwen-coding-plan",
        base_url: "https://coding-intl.dashscope.aliyuncs.com/v1",
        models: &[
            "qwen3-coder-plus",
            "qwen3-coder-next",
            "qwen3.7-plus",
            "qwen3.6-plus",
            "qwen3.5-plus",
            "glm-5",
            "glm-4.7",
            "kimi-k2.5",
            "MiniMax-M2.5",
        ],
        models_url: "",
    },
    // ── Qwen Global ──
    ProviderPreset {
        id: "qwen-global",
        name: "Qwen Global",
        kind: "openai",
        base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        models: &[
            "qwen3.7-plus",
            "qwen3.7-max",
            "qwen3.6-plus",
            "qwen3-coder-next",
        ],
        models_url: "",
    },
    // ── StepFun ──
    ProviderPreset {
        id: "stepfun",
        name: "StepFun",
        kind: "openai",
        base_url: "https://api.stepfun.com/step_plan/v1",
        models: &["step-3.7-flash", "step-3.5-flash"],
        models_url: "",
    },
    // ── NovitaAI ──
    ProviderPreset {
        id: "novita",
        name: "NovitaAI",
        kind: "openai",
        base_url: "https://api.novita.ai/openai/v1",
        models: &[
            "deepseek/deepseek-v4-pro",
            "qwen/qwen3.7-max",
            "zai-org/glm-5.2",
        ],
        models_url: "",
    },
    // ── HuggingFace ──
    ProviderPreset {
        id: "huggingface",
        name: "HuggingFace",
        kind: "openai",
        base_url: "https://router.huggingface.co/v1",
        models: &[
            "zai-org/GLM-5.2",
            "Qwen/Qwen3.5-72B-Instruct",
            "deepseek-ai/DeepSeek-V3.2",
        ],
        models_url: "",
    },
    // ── Ollama Cloud ──
    ProviderPreset {
        id: "ollama-cloud",
        name: "Ollama Cloud",
        kind: "openai",
        base_url: "https://ollama.com/v1",
        models: &[
            "glm-5.2",
            "kimi-k2.7-code",
            "deepseek-v4-pro",
            "deepseek-v4-flash",
        ],
        models_url: "",
    },
];
