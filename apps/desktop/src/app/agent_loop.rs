//! 对话的驱动层：**用老 agent 循环**（`ueberneon::state_agent`），不另起一套。
//!
//! 老循环是一台状态机：
//!
//! ```text
//! AgentCore → request_stream()  ──► Running<Streaming>
//!                                     │ stream_message()
//!                    ┌────────────────┴───────────────┐
//!              Done(AgentCore)              Continue(Executing)
//!                                                   │ execute()
//!                                                   ▼
//!                                            Running<Streaming> → …
//! ```
//!
//! 这一层只做三件事：把材料/知识上下文摆进 `messages`、把网络工具注册进
//! `Registry`、把状态机推到 `Done` 并取出最后那段回答。**审批、事件、取消、
//! 工具结果回灌、轮数控制全在老的 `running.rs` 里**，这里不重写。
//!
//! 老循环不碰旧库：`running.rs` 里没有任何 `crate::db` 调用。只有
//! `AgentCore::push_message` / `persist_usage` 会写旧库，所以这里**不用**
//! `accept_message`，直接把消息塞进 `AgentCore::messages`。
//!
//! 工具集（`AGENTS.md` §2.1）：
//!
//! - `WebSearch` —— 只读，搜一次给回标题/URL/摘要；
//! - `WebFetch` —— 只读，抓一页转成文本（老工具，带 SSRF 防护）。
//!
//! 两个都不写正式知识，所以不需要审批：`ApprovalGate` 用 `UserApprovalGate`，
//! 只读工具直接放行。

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use ueberneon_agent_loop::agent::{
    Agent, AgentCore, AgentHandler, InterruptState, Running, StreamResult, Streaming,
    UserApprovalGate,
};
use ueberneon_agent_loop::tools::{Registry, WebSearch, register_web_tools};
use ueberneon_storage::Store;

use super::model;
use ueberneon_agent::chat::{self, ChatReply, ContextOptions, Focus, HistoryTurn};
use ueberneon_knowledge::KnowledgeService;

/// 一轮对话最多几次「模型请求」（首轮 + 工具续跑）。
///
/// 老循环自己不会停：模型一直要工具它就一直执行。桌面对话必须有上限，
/// 否则一次提问可能变成几十次搜索。
pub const MAX_ROUNDS: u32 = 6;

/// 老循环需要的运行参数。
pub struct RunInput {
    pub question: String,
    pub focus: Focus,
    pub history: Vec<HistoryTurn>,
    pub options: ContextOptions,
    /// 搜索来源（稳定短名，如 `wikipedia`）与 token。
    pub search_provider: String,
    pub search_token: Option<String>,
    /// `AgentCore` 要求的工作目录（本项目里只用于工具的相对路径，网络工具不看它）。
    pub work_dir: PathBuf,
}

/// 一轮对话真正发出去、收回来的东西。
///
/// 只活在内存里：它是调试视图，不是产品数据（消息本身已经落库了，再存一份
/// prompt 等于把库变成 prompt 存档）。
#[derive(Debug)]
pub struct ChatTrace {
    /// 发出去的消息：system + 历史 + 带【来源】的提问。
    pub input: Vec<llm::Message>,
    /// 模型与工具之间的往返：assistant（content / reasoning / tool_calls）与 tool 结果。
    pub process: Vec<llm::Message>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl ChatTrace {
    /// 这一轮调了几次工具。
    pub fn tool_calls(&self) -> usize {
        self.process
            .iter()
            .filter(|m| !m.tool_calls.is_empty())
            .map(|m| m.tool_calls.len())
            .sum()
    }

    /// 输入里那条用户消息带了几条来源（`【来源】` 段里的 `[n]`）。
    pub fn source_count(&self) -> usize {
        self.input
            .iter()
            .filter(|m| m.role == llm::Role::User)
            .filter_map(|m| m.content.as_deref())
            .last()
            .map(|text| {
                text.split("\n\n【问题】")
                    .next()
                    .unwrap_or("")
                    .lines()
                    .filter(|line| {
                        let t = line.trim_start();
                        t.starts_with('[') && t.contains("] ")
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}

/// 一轮对话的结果：回答 + 它的过程。
///
/// `trace` 只用于**落库**（`chat::save_exchange`）；界面显示的轨迹一律从库里读，
/// 免得内存里留第二份、两边漂。
#[derive(Debug)]
pub struct RunResult {
    pub reply: ChatReply,
    pub trace: ChatTrace,
}

/// 跑完一轮对话，返回最后那段回答与它引用的本地来源。
///
/// 必须在 tokio runtime 里调用：老循环的 `execute` 会 `tokio::spawn` 审批管道线程。
pub async fn ask(
    config: model::LlmConfig,
    store: Arc<Store>,
    knowledge: Arc<dyn KnowledgeService>,
    input: RunInput,
) -> Result<RunResult> {
    if input.question.trim().is_empty() {
        return Err(anyhow!("问题是空的"));
    }
    let provider = model::provider_for(&config).map_err(|e| anyhow!("{e}"))?;
    ask_with_provider(provider, store, knowledge, input).await
}

/// 同 [`ask`]，但 provider 由调用方给（测试用假 provider 跑真实循环）。
pub async fn ask_with_provider(
    provider: Box<dyn llm::Provider>,
    store: Arc<Store>,
    knowledge: Arc<dyn KnowledgeService>,
    input: RunInput,
) -> Result<RunResult> {
    if input.question.trim().is_empty() {
        return Err(anyhow!("问题是空的"));
    }

    // 1. 本地上下文：和老路径（`chat::ask`）用同一份拼装逻辑，不另写一套。
    let sources = chat::build_context(
        &store,
        knowledge.as_ref(),
        &input.question,
        &input.focus,
        &input.options,
    )?;
    let request = chat::build_chat_request(&input.question, &sources, &input.history, 2000);

    // 2. 工具注册表：只放网络工具。别的工具（bash / 文件编辑）不属于这个对话。
    let registry = Registry::new();
    register_web_tools(
        &registry,
        WebSearch::new(input.search_provider.clone(), input.search_token.clone()),
    );
    debug_assert!(
        registry.get("WebSearch").is_some() && registry.get("WebFetch").is_some(),
        "网络工具没进注册表"
    );

    // 3. AgentCore：provider + registry + 消息历史。注意**不用** accept_message
    //    （那条路会写旧库），直接把拼装好的消息塞进去。
    let mut core = AgentCore::new(
        provider,
        registry,
        input.work_dir,
        None,
        format!("desktop-{}", Store::next_id("conv")),
        0.3,
        Some(2000),
        64_000,
        "desktop-chat".to_string(),
        false,
    );
    // 不接 `HistorySink`：新桌面端有自己的库（`knowledge-os/`），这轮对话不写旧库。
    // 发出去的那份先留一份：它就是「上下文」面板要显示的输入。
    let sent = request.messages.clone();
    core.messages = request.messages;

    // 4. 把状态机推到 Done。老循环自己负责续跑，这里只管轮数上限。
    let core = drive(core).await?;
    let answer = core.last_assistant_output();
    if answer.trim().is_empty() {
        return Err(anyhow!("模型没有给出回答"));
    }

    let cited = chat::cited_sources(&answer, &sources);
    let used_all_sources = sources.len();
    // 过程 = 跑完之后多出来的那些消息（assistant 轮 + tool 结果）。
    let process = core.messages[sent.len().min(core.messages.len())..].to_vec();
    Ok(RunResult {
        reply: ChatReply {
            answer,
            sources,
            cited,
            used_all_sources,
        },
        trace: ChatTrace {
            input: sent,
            process,
        },
    })
}

/// 状态机驱动：Streaming → (Done | Executing→Streaming) 直到给出回答。
async fn drive(mut core: AgentCore) -> Result<AgentCore> {
    let stream = core
        .request_stream()
        .await
        .map_err(|e| anyhow!("{}", interrupt_message(e)))?;
    let handler = AgentHandler::default();
    let (running, _events) = Running::init(
        Streaming::init(stream),
        tokio_util::sync::CancellationToken::new(),
        handler,
        Box::new(UserApprovalGate),
    );
    let mut agent = Agent {
        running,
        agent: core,
    };

    let mut rounds = 0u32;
    loop {
        rounds += 1;
        match agent.stream_message().await {
            Ok(StreamResult::Done(done)) => return Ok(done.agent),
            Ok(StreamResult::Continue(executing)) => {
                if rounds >= MAX_ROUNDS {
                    // 到上限就把它已经说出来的话交出去，别把整轮对话判死。
                    let core = executing.agent;
                    let said = core.last_assistant_output();
                    return if said.trim().is_empty() {
                        Err(anyhow!("工具往返超过 {MAX_ROUNDS} 轮，模型仍未给出回答"))
                    } else {
                        Ok(core)
                    };
                }
                agent = executing
                    .execute()
                    .await
                    .map_err(|e| anyhow!("{}", interrupt_message(e)))?;
            }
            Err(e) => return Err(anyhow!("{}", interrupt_message(e))),
        }
    }
}

/// 老循环的中断状态转人话。
fn interrupt_message(state: InterruptState) -> String {
    match state {
        InterruptState::Cancelled => "对话已取消".to_string(),
        InterruptState::Error(message) => message,
    }
}

/// 给测试与调用方看的：这次对话会注册哪些工具。
#[cfg_attr(not(test), allow(dead_code))]
pub fn tool_names() -> Vec<&'static str> {
    let registry = Registry::new();
    register_web_tools(&registry, WebSearch::defaults());
    registry
        .schemas()
        .into_iter()
        .map(|schema| match schema.name.as_str() {
            "WebSearch" => "WebSearch",
            "WebFetch" => "WebFetch",
            _ => "unknown",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conversation_registers_exactly_the_two_web_tools() {
        let mut names = tool_names();
        names.sort_unstable();
        // 注册表按名字母序给 schema（前缀缓存友好），所以这里也排序比较。
        assert_eq!(
            names,
            vec!["WebFetch", "WebSearch"],
            "只要这两个，别的工具不该进这个对话"
        );
    }

    #[test]
    fn the_web_tools_do_not_need_approval() {
        use ueberneon_agent_loop::agent::ApprovalGate as _;
        let gate = UserApprovalGate;
        for name in ["WebSearch", "WebFetch"] {
            assert_eq!(
                gate.decide(name, &serde_json::json!({}), true),
                ueberneon_agent_loop::permission::Decision::Allow,
                "{name} 是只读工具，不该弹审批"
            );
        }
    }

    /// 假 provider：按剧本吐 chunk，并记下收到的请求。
    struct Scripted {
        script: std::sync::Mutex<std::collections::VecDeque<Vec<llm::Chunk>>>,
        seen: std::sync::Mutex<Vec<llm::Request>>,
    }

    impl Scripted {
        fn new(script: Vec<Vec<llm::Chunk>>) -> Self {
            Self {
                script: std::sync::Mutex::new(script.into()),
                seen: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl llm::Provider for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }
        async fn stream(
            &self,
            req: &llm::Request,
        ) -> Result<llm::provider::ChunkStream, llm::ProviderError> {
            self.seen.lock().unwrap().push(req.clone());
            let next = self
                .script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| vec![llm::Chunk::Text("（剧本用尽）".into())]);
            Ok(Box::pin(futures::stream::iter(next.into_iter().map(Ok))))
        }
    }

    fn workspace_fixture(tag: &str) -> (Arc<Store>, Arc<dyn KnowledgeService>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pkos-loop-{tag}-{}", Store::next_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let knowledge: Arc<dyn KnowledgeService> = Arc::new(
            ueberneon_knowledge::SqliteKnowledgeService::new(store.clone()),
        );
        (store, knowledge, dir)
    }

    /// 过程记录：发出去的输入与收回来的往返都要留下，工具调用/来源计数要对得上。
    ///
    /// 不打网络：脚本 provider 只回一段文字。
    #[test]
    fn a_run_keeps_what_was_sent_and_what_came_back() {
        let (store, knowledge, dir) = workspace_fixture("trace");
        let provider = Arc::new(Scripted::new(vec![vec![llm::Chunk::Text(
            "你好，有什么想一起看的？".into(),
        )]]));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = runtime
            .block_on(ask_with_provider(
                Box::new(SharedProvider(provider)),
                store,
                knowledge,
                RunInput {
                    question: "你好".into(),
                    focus: Focus::default(),
                    history: Vec::new(),
                    options: ContextOptions::default(),
                    search_provider: "wikipedia".into(),
                    search_token: None,
                    work_dir: dir,
                },
            ))
            .expect("应当跑通");

        assert_eq!(run.reply.answer, "你好，有什么想一起看的？");
        // 输入：system + 带【来源】的提问。
        assert_eq!(run.trace.input.len(), 2, "{:?}", run.trace.input);
        assert_eq!(run.trace.input[0].role, llm::Role::System);
        let question = run.trace.input[1].content.clone().unwrap_or_default();
        assert!(question.contains("【来源】"), "{question}");
        assert!(question.contains("【问题】"), "{question}");
        // 过程：模型这一轮的回答。
        assert_eq!(run.trace.process.len(), 1, "{:?}", run.trace.process);
        assert_eq!(run.trace.process[0].role, llm::Role::Assistant);
        assert_eq!(run.trace.tool_calls(), 0);
        assert_eq!(run.trace.source_count(), 0, "空库不该有来源");
    }

    /// 真走一遍老循环：模型要 WebSearch → 循环执行工具 → 结果回灌 → 第二轮给答案。
    ///
    /// 需要网络（搜索真的发出去），`--ignored` 才跑。
    #[test]
    #[ignore = "需要网络"]
    fn the_legacy_loop_runs_a_real_web_search_and_returns_an_answer() {
        let (store, knowledge, dir) = workspace_fixture("real");
        let provider = Arc::new(Scripted::new(vec![
            vec![llm::Chunk::ToolCallComplete(llm::ToolCall {
                id: "c1".into(),
                name: "WebSearch".into(),
                arguments: r#"{"query":"vector space","limit":3}"#.into(),
                diff: String::new(),
                added: 0,
                removed: 0,
            })],
            vec![llm::Chunk::Text("向量空间是…".into())],
        ]));

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let reply = runtime
            .block_on(ask_with_provider(
                Box::new(SharedProvider(provider.clone())),
                store,
                knowledge,
                RunInput {
                    question: "什么是向量空间？".into(),
                    focus: Focus::default(),
                    history: Vec::new(),
                    options: ContextOptions::default(),
                    search_provider: "wikipedia".into(),
                    search_token: None,
                    work_dir: dir,
                },
            ))
            .expect("老循环应当跑通");

        assert_eq!(reply.reply.answer, "向量空间是…");
        let seen = provider.seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "一轮工具 + 一轮回答");
        assert!(
            seen[0].tools.iter().any(|t| t.name == "WebSearch"),
            "工具清单里要有 WebSearch：{:?}",
            seen[0].tools.iter().map(|t| &t.name).collect::<Vec<_>>()
        );
        let tool_message = seen[1]
            .messages
            .iter()
            .find(|m| m.role == llm::Role::Tool)
            .expect("工具结果要回灌给模型");
        let payload = tool_message.content.clone().unwrap_or_default();
        assert!(payload.contains("\"results\""), "搜索结果要回灌：{payload}");
        assert!(
            !payload.contains("\"error\""),
            "来源此刻应当可用：{payload}"
        );
    }

    /// 把 `Arc<dyn Provider>` 塞进 `Box<dyn Provider>`。
    struct SharedProvider(Arc<Scripted>);

    #[async_trait::async_trait]
    impl llm::Provider for SharedProvider {
        fn name(&self) -> &str {
            self.0.name()
        }
        async fn stream(
            &self,
            req: &llm::Request,
        ) -> Result<llm::provider::ChunkStream, llm::ProviderError> {
            self.0.stream(req).await
        }
    }

    #[test]
    fn an_empty_question_is_refused() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("pkos-loop-{}", Store::next_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
        let store = Arc::new(Store::open(ws).unwrap());
        let knowledge: Arc<dyn KnowledgeService> = Arc::new(
            ueberneon_knowledge::SqliteKnowledgeService::new(store.clone()),
        );
        let config = model::LlmConfig {
            base_url: "http://127.0.0.1:1/v1".into(),
            model: "m".into(),
            api_key: "k".into(),
        };
        let err = runtime
            .block_on(ask(
                config,
                store,
                knowledge,
                RunInput {
                    question: "   ".into(),
                    focus: Focus::default(),
                    history: Vec::new(),
                    options: ContextOptions::default(),
                    search_provider: "wikipedia".into(),
                    search_token: None,
                    work_dir: dir,
                },
            ))
            .expect_err("空问题必须拒绝");
        assert!(err.to_string().contains("问题是空的"), "{err}");
    }
}
