// ── AgentManager：全局 Agent 缓存 ──
//
// 以 conversation_id 为 key，管理 Agent 的生命周期。
// 使用 remove + register 模式避免锁跨 await 持有。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

use super::prompts::{PromptBuilder, PromptContext};
use super::{AgentCore, AgentHandler};
use crate::db::metadata::agent_config::AgentConfigRow;
use crate::tools::Registry;
use crate::tools::register_builtins;

use llm;

/// Agent 运行时配置（从 AgentConfigRow 转换而来）
#[derive(Clone)]
pub struct AgentConfig {
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    /// provider 的 kind（openai | qwen-coding-plan …），决定用哪个 provider 实现。
    pub provider_kind: String,
    pub system_prompt: String,
    pub temperature: f64,
    pub max_tokens: Option<u32>,
    pub context_window: u32, // 上下文窗口上限
    pub agent_type: String,
    pub enabled_tools: Vec<String>,
}

impl AgentConfig {
    /// 从数据库行构建运行配置
    pub fn from_row(row: &AgentConfigRow) -> anyhow::Result<Self> {
        let decoded_key = if !row.api_key.is_empty() {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD
                .decode(row.api_key.as_bytes())
                .ok()
                .and_then(|v| String::from_utf8(v).ok())
                .unwrap_or_default()
        } else {
            anyhow::bail!("api_key is empty")
        };
        Ok(Self {
            model: row.model.clone(),
            base_url: row.base_url.clone(),
            api_key: decoded_key,
            provider_kind: "openai".to_string(), // 行内快照配置无 kind,按通用 OpenAI 兼容处理
            system_prompt: row.system_prompt.clone(),
            temperature: row.temperature,
            max_tokens: row.max_tokens,
            context_window: row
                .context_window
                .unwrap_or(crate::model::DEFAULT_CONTEXT_WINDOW),
            agent_type: row.agent_type.clone(),
            enabled_tools: serde_json::from_str(&row.tools).unwrap_or_default(),
        })
    }
}

/// 全局 Agent 管理器
pub struct AgentManager {
    agents: RwLock<HashMap<String, AgentCore>>,
}

impl AgentManager {
    /// 获取全局单例
    pub fn get() -> &'static Self {
        static INSTANCE: OnceLock<AgentManager> = OnceLock::new();
        INSTANCE.get_or_init(|| AgentManager {
            agents: RwLock::new(HashMap::new()),
        })
    }

    /// 根据 AgentConfig 构建 provider + registry + hooks + Agent
    fn build_agent_inner(
        conversation_id: String,
        project_id: Option<String>,
        cfg: &AgentConfig,
    ) -> Result<(AgentCore, AgentHandler), String> {
        tracing::info!(
            target: "agent",
            conversation_id = %conversation_id,
            model = %cfg.model,
            agent_type = %cfg.agent_type,
            tools = cfg.enabled_tools.len(),
            // todo 临时打印
            api_key = %cfg.api_key,
            has_system_prompt = !cfg.system_prompt.is_empty(),
            "building agent"
        );

        // 阅读助手对话（书旁对话/解释）：只注册读书/搜索/引用工具。
        // 其 provider 固定走通用 OpenAI 兼容实现——百炼 Coding Plan 端点只
        // 用于编码任务，接一般性问答（解释书籍内容）会不返回；QwenCodingPlanProvider
        // 仅用于主 Agent 等编码场景（由 build_agent_inner 下方的 kind 路由决定）。
        let book_chat = crate::db::with_db(|conn| {
            crate::db::metadata::conversation::get(conn, &conversation_id)
                .ok()
                .flatten()
                .and_then(|c| c.agent_config_id)
                .as_deref()
                == Some(crate::book_chat::READ_HELPER_AGENT_ID)
        });

        let provider: Box<dyn llm::Provider> = if book_chat {
            Box::new(
                llm::OpenAiProvider::new(
                    cfg.model.clone(),
                    cfg.base_url.clone(),
                    cfg.model.clone(),
                    cfg.api_key.clone(),
                    None,
                    false,
                    None,
                )
                .map_err(|e| format!("provider error: {e}"))?,
            )
        } else {
            // 按 provider kind 选择实现：qwen-coding-plan → QwenCodingPlanProvider，
            // 其余走通用 OpenAiProvider。
            llm::build_openai_compatible_provider(
                &cfg.provider_kind,
                cfg.model.clone(),
                cfg.base_url.clone(),
                cfg.model.clone(),
                cfg.api_key.clone(),
                None,
                false,
                None,
            )
            .map_err(|e| format!("provider error: {e}"))?
        };

        let registry = Registry::new();
        let pid = project_id
            .clone()
            .unwrap_or_else(|| crate::db::DEFAULT_PROJECT_ID.to_string());

        let project_row = crate::db::with_db(|conn| {
            crate::db::metadata::project::get(conn, &pid)
                .map_err(|e| format!("db error: {e}"))?
                .ok_or(format!("{} project not found", pid))
        })?;

        let project_path = PathBuf::from(project_row.path);

        if book_chat {
            crate::tools::register_book_tools(&registry);
        } else {
            register_builtins(&registry, &project_path);
        }

        // 如果配置了启用工具列表，移除未启用的工具
        if !cfg.enabled_tools.is_empty() {
            let all_schemas = registry.schemas();
            let enabled_set: std::collections::HashSet<String> =
                cfg.enabled_tools.iter().cloned().collect();
            for schema in &all_schemas {
                if !enabled_set.contains(&schema.name) {
                    registry.remove_prefix(&schema.name);
                }
            }
        }

        // 构建 PromptContext（必须在 Agent::new 之前，因为 registry / project_path 会被 move）
        let ctx = PromptContext {
            workspace_path: project_path.display().to_string(),
            project_name: project_row.name.clone(),
            tool_list: registry
                .schemas()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            env_info: PromptContext::default().env_info,
        };

        let mut agent = AgentCore::new(
            provider, // 已是 Box<dyn Provider>（按 kind 选择的实现）
            registry,
            project_path,
            project_id,
            conversation_id.clone(),
            cfg.temperature,
            cfg.max_tokens,
            cfg.context_window,
            cfg.agent_type.clone(),
            book_chat,
        )
        // 旧 App 的对话要落旧库：接上 SQLite sink（crate 本身不碰数据库）。
        .with_history(std::sync::Arc::new(super::history::SqliteHistorySink));
        // 优先使用传入的 system_prompt，否则使用 DB 配置中的
        let template = {
            if book_chat {
                let book = crate::db::with_db(|conn| {
                    if let Some(mapping) =
                        crate::db::metadata::book_chat::get_by_conversation(conn, &conversation_id)
                            .ok()
                            .flatten()
                    {
                        return crate::books::get(conn, &mapping.book_id).ok().flatten();
                    }
                    None
                });
                let plan_books = crate::db::with_db(|conn| {
                    crate::books::list_by_project(conn, &pid).unwrap_or_default()
                });
                match book {
                    Some(b) => crate::book_chat::build_system_prompt(
                        &b.name,
                        &b.id,
                        &project_row.name,
                        &pid,
                        &plan_books,
                    ),
                    None => crate::book_chat::build_system_prompt(
                        "未知书籍",
                        "unknown",
                        &project_row.name,
                        &pid,
                        &plan_books,
                    ),
                }
            } else {
                let s = cfg.system_prompt.trim().to_string();
                if s.is_empty() {
                    super::main_agent::defautlt_main_agent_prompt()
                } else {
                    s
                }
            }
        };

        let sp = PromptBuilder::init_for(&cfg.agent_type, &ctx)
            .with_template(template)
            .build();
        agent.init_history(sp);

        // handler 是运行时控制句柄（action_mode / agent_mode / current_plan）：
        // 不随 AgentCore 存储，由 manager 创建并交给前端/运行调用方，
        // 进入 Running 后随状态变换流转
        let handler = AgentHandler::default();

        Ok((agent, handler))
    }

    /// 初始化或获取 Agent。
    ///
    /// - `conv_id = None`：新建对话，生成 id，创建 Agent，注册，返回 (id, handler)。
    /// - `conv_id = Some(id)`：优先从缓存返回；缓存 miss 则从 DB 重建并注册，返回 handler。
    pub fn init_or_get(
        &self,
        conv_id: Option<String>,
        project_id: Option<String>,
        agent_config_id: Option<&str>,
        parent_conversation_id: Option<&str>,
    ) -> Result<(String, AgentHandler), String> {
        match conv_id {
            Some(id) => {
                // 缓存命中（agent 已在缓存）→ Ok(None)，无新 handler；
                // 新构建 → Ok(Some(handler))
                let handler = self.init(&id)?.unwrap_or_else(AgentHandler::default);
                Ok((id, handler))
            }
            None => {
                let id = crate::db::metadata::conversation::generate_conversation_id();
                // 从 DB 读取 agent 配置
                let agent_config = agent_config_id
                    .map(|ac_id| Self::read_agent_config(ac_id))
                    .unwrap_or_else(|| Err("no agent config selected".to_string()))?;
                tracing::info!(
                    target: "agent",
                    conversation_id = %id,
                    agent_config_id = ?agent_config_id,
                    "creating new conversation"
                );
                // 创建 conversation 数据库行
                crate::db::with_db(|conn| {
                    let pid = project_id
                        .as_deref()
                        .unwrap_or(crate::db::DEFAULT_PROJECT_ID);
                    if let Err(e) = conn.execute(
                        "INSERT INTO conversations (id, project_id, parent_conversation_id, title, updated_at, created_at, agent_config_id) VALUES (?1, ?2, ?3, '', ?4, ?5, ?6)",
                        rusqlite::params![id, pid, parent_conversation_id, chrono::Local::now().to_rfc3339(), chrono::Local::now().to_rfc3339(), agent_config_id],
                    ) { tracing::error!(target:"db", error=%e, "insert conversation"); }
                });
                let (agent, handler) =
                    Self::build_agent_inner(id.clone(), project_id, &agent_config)?;
                self.agents
                    .write()
                    .expect("agents lock poisoned")
                    .insert(id.clone(), agent);
                Ok((id, handler))
            }
        }
    }

    /// 初始化 Agent 并返回运行时控制句柄。
    ///
    /// - `Ok(None)`：agent 已在缓存（无需重建），无新 handler——调用方应沿用前端
    ///   runtime 里已有的 handler（其 `current_plan` 等运行时状态跨 run 保留）
    /// - `Ok(Some(handler))`：agent 不在缓存，已从 DB 重建并注册，返回新 handler
    /// - `Err(String)`：重建失败 / 会话不存在
    pub fn init(&self, id: &str) -> Result<Option<AgentHandler>, String> {
        {
            let agents = self.agents.read().expect("agents lock poisoned");
            if agents.contains_key(id) {
                return Ok(None);
            }
        }
        // 从 DB 重建
        let (conv, msgs) = crate::db::with_db(|conn| -> Result<_, String> {
            let exists = crate::db::metadata::conversation::get(conn, &id)
                .map_err(|e| format!("db error: {e}"))?
                .is_some();
            if !exists {
                return Err(format!("conversation {id} not found"));
            }
            let conv = crate::db::metadata::conversation::get(conn, &id)
                .map_err(|e| format!("db error: {e}"))?
                .ok_or(format!("conversation not found"))?;
            let msgs =
                crate::db::metadata::message::list_as_llm_messages(conn, &id).unwrap_or_default();
            Ok((conv, msgs))
        })?;

        // 读取 conversation 关联的 agent 配置
        let agent_config = conv
            .agent_config_id
            .as_deref()
            .map(Self::read_agent_config)
            .unwrap_or_else(|| Err(format!("no agent config for conversation {id}")))?;

        let (mut agent, handler) =
            Self::build_agent_inner(id.to_string(), Some(conv.project_id), &agent_config)?;
        agent.messages.extend(msgs);
        self.agents
            .write()
            .expect("agents lock poisoned")
            .insert(id.to_string(), agent);
        Ok(Some(handler))
    }

    /// 根据 agent_config_id 从 DB 读取配置并转为 AgentConfig
    /// 读取 Agent 运行配置(供完整 Agent 与轻量 React 循环共用)。
    /// SubAgent 始终从 provider 实例实时解析 base_url/api_key;
    /// 行内未配置时回退默认 SubAgent 设置。
    pub fn read_agent_config(agent_config_id: &str) -> Result<AgentConfig, String> {
        tracing::info!(
            target: "agent",
            agent_config_id = %agent_config_id,
            "reading agent config from db"
        );
        let row = crate::db::with_db(|conn| {
            crate::db::metadata::agent_config::get(conn, agent_config_id)
                .map_err(|e| format!("db error: {e}"))?
                .ok_or_else(|| format!("agent config {agent_config_id} not found"))
        })?;

        // SubAgent:运行时始终从 provider 实例解析 base_url/api_key,
        // 不依赖行内保存的快照字段;行内 model/实例为空时使用默认 SubAgent 配置。
        if row.agent_type == "SubAgent" {
            let (model, inst_id) = if !row.model.is_empty() && !row.provider_instance_id.is_empty()
            {
                (row.model.clone(), row.provider_instance_id.clone())
            } else {
                let s = crate::settings::get();
                let default_inst = s.general.default_subagent_provider_instance_id;
                let default_model = s.general.default_subagent_model;
                if default_inst.is_empty() || default_model.is_empty() {
                    return Err(format!(
                        "子 Agent '{}' 未配置 Provider/Model。请在 设置 > Sub Agents 中配置默认 SubAgent Provider 和 Model",
                        row.name
                    ));
                }
                (default_model, default_inst)
            };
            let (base_url, api_key, provider_kind) = Self::resolve_instance_credentials(&inst_id);
            if base_url.is_empty() {
                return Err(format!(
                    "子 Agent '{}' 的 provider 实例不存在或未配置:{inst_id}",
                    row.name
                ));
            }
            return Ok(AgentConfig {
                model,
                base_url,
                api_key,
                provider_kind,
                system_prompt: row.system_prompt,
                temperature: row.temperature,
                max_tokens: row.max_tokens,
                context_window: row
                    .context_window
                    .unwrap_or(crate::model::DEFAULT_CONTEXT_WINDOW),
                agent_type: row.agent_type,
                enabled_tools: serde_json::from_str(&row.tools).unwrap_or_default(),
            });
        }

        AgentConfig::from_row(&row).map_err(|e| format!("{e}"))
    }

    /// 从 provider 实例解析 base_url、解码后的 api_key（本地服务允许空 key）与 provider kind。
    fn resolve_instance_credentials(inst_id: &str) -> (String, String, String) {
        crate::db::with_db(|conn| {
            let inst = crate::db::metadata::provider_instance::get(conn, inst_id)
                .ok()
                .flatten();
            let (raw_key, prov_id) = match inst {
                Some(ref i) => (i.api_key.clone(), i.provider_id.clone()),
                None => (String::new(), String::new()),
            };
            let prov = crate::db::metadata::provider::get(conn, &prov_id)
                .ok()
                .flatten();
            let url = prov
                .as_ref()
                .map(|p| p.base_url.clone())
                .unwrap_or_default();
            let kind = prov.map(|p| p.kind).unwrap_or_else(|| "openai".to_string());
            let decoded_key = if !raw_key.is_empty() {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(raw_key.as_bytes())
                    .ok()
                    .and_then(|v| String::from_utf8(v).ok())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            (url, decoded_key, kind)
        })
    }

    /// 从缓存移除并返回 Agent（ownership 转移，适合取出后异步执行）。
    pub fn remove(&self, id: &str) -> Option<AgentCore> {
        self.agents
            .write()
            .expect("agents lock poisoned")
            .remove(id)
    }

    /// 将 Agent 注册回缓存。
    pub fn register(&self, agent: AgentCore) {
        let id = agent.conversation_id.clone();
        self.agents
            .write()
            .expect("agents lock poisoned")
            .insert(id, agent);
    }

    /// 检查对话是否存在（缓存 or DB）。
    pub fn exists(&self, id: &str) -> Result<bool, String> {
        if self
            .agents
            .read()
            .expect("agents lock poisoned")
            .contains_key(id)
        {
            return Ok(true);
        }
        let found = crate::db::with_db(|conn| {
            crate::db::metadata::conversation::get(conn, id).map_err(|e| format!("db error: {e}"))
        })?
        .is_some();
        Ok(found)
    }
}
