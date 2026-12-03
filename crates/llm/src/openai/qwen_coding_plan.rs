//! 阿里云百炼「Coding Plan / Token Plan」专用 Provider。
//!
//! 端点（OpenAI 兼容协议）:
//! - 国内 Token Plan 专有端点: `https://token-plan.<region>.maas.aliyuncs.com/compatible-mode/v1`
//!   （北京: `https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1`）
//! - Coding Plan 国外端点: `https://coding-intl.dashscope.aliyuncs.com/v1`
//!
//! 专为 Agent 化编码场景提供（qwen3-coder 系列 + 其他编码模型）。
//!
//! 与通用 `OpenAiProvider` 分开实现,原因:
//! - 请求:不发送 `stream_options`/`include_usage`(百炼可能拒绝未知参数),
//!   usage 改为可选解析;不发送 thinking/reasoning_effort 类参数;
//! - 响应:思考模型输出 `reasoning_content`(原样透传);
//! - 工具调用增量与 OpenAI 规范不一致是阿里系端点的已知问题(缺 id、缺 index、
//!   index 漂移、arguments 以对象返回),这里由 `ToolCallAssembler` 兜底——
//!   通用端点(DeepSeek/OpenAI 等)不受影响。

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use futures::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_stream::wrappers::ReceiverStream;

use crate::provider::{
    Chunk, ChunkStream, Message, Provider, ProviderError, Request, Role, ToolCall, ToolSchema,
    Usage,
};
use crate::retry;

/// 空闲超时：流式过程中超过该时长没有新行则视为中断。
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// 连接/首发前断线重试次数。
const MAX_RECONNECTS: u32 = 2;
/// 通道容量：缓冲流式 chunk,避免解析任务阻塞。
const CHANNEL_CAP: usize = 64;

/// 阿里云百炼 Coding Plan / Token Plan 的 OpenAI 兼容实现。
pub struct QwenCodingPlanProvider {
    name: String,
    base_url: String, // 如 "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"
    model: String,
    api_key: String,
    client: Client,
    vision: bool,
    vision_detail: String,
}

impl QwenCodingPlanProvider {
    pub fn new(
        name: String,
        base_url: String,
        model: String,
        api_key: String,
        vision: bool,
        vision_detail: Option<String>,
    ) -> Result<Self, ProviderError> {
        if base_url.is_empty() {
            return Err(ProviderError::Config("base_url is required".into()));
        }
        if model.is_empty() {
            return Err(ProviderError::Config("model is required".into()));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| ProviderError::Config(format!("http client: {e}")))?;
        Ok(Self {
            name,
            base_url,
            model,
            api_key,
            client,
            vision,
            vision_detail: vision_detail.unwrap_or_default(),
        })
    }
}

#[async_trait::async_trait]
impl Provider for QwenCodingPlanProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn stream(&self, req: &Request) -> Result<ChunkStream, ProviderError> {
        let body = self.build_request_body(req);

        tracing::info!(
            target: "llm",
            provider = "qwen-coding-plan",
            model = %self.model,
            messages = req.messages.len(),
            tools = req.tools.len(),
            "llm request"
        );

        let resp = retry::send_with_retry(
            &self.client,
            &format!("{}/chat/completions", self.base_url),
            &self.api_key,
            &body,
        )
        .await?;

        let (tx, rx) = mpsc::channel(CHANNEL_CAP);
        let client = self.client.clone();
        let base_url = self.base_url.clone();
        let api_key = self.api_key.clone();
        let body2 = body.clone();
        tokio::spawn(async move {
            stream_with_reconnect(&client, &base_url, &api_key, &body2, resp, &tx).await;
        });

        Ok(Box::pin(ReceiverStream::new(rx)))
    }
}

// ── 请求体构建 ──────────────────────────────────────────────────────────────

impl QwenCodingPlanProvider {
    fn build_request_body(&self, req: &Request) -> Value {
        let mut body = json!({
            "model": self.model,
            "messages": self.build_messages(&req.messages),
            "stream": true,
            "temperature": req.temperature,
            "max_tokens": req.max_tokens,
        });
        // 注意：不发送 stream_options/include_usage —— 百炼 Coding Plan
        // 对未知参数较为敏感，usage 按可选解析。
        if !req.tools.is_empty() {
            body["tools"] = self.build_tools(&req.tools);
        }
        body
    }

    fn build_messages(&self, msgs: &[Message]) -> Vec<Value> {
        let msgs = crate::repair::sanitize_tool_pairing(msgs);
        msgs.iter()
            .map(|m| {
                let mut obj = json!({ "role": m.role });

                // 多模态：content 转为数组
                if self.vision && m.role == Role::User && !m.images.is_empty() {
                    let mut content: Vec<Value> = Vec::new();
                    if let Some(ref text) = m.content {
                        if !text.is_empty() {
                            content.push(json!({"type": "text", "text": text}));
                        }
                    }
                    for img in &m.images {
                        let mut image_obj = json!({
                            "type": "image_url",
                            "image_url": {"url": img},
                        });
                        if !self.vision_detail.is_empty() {
                            image_obj["image_url"]["detail"] = json!(self.vision_detail);
                        }
                        content.push(image_obj);
                    }
                    obj["content"] = json!(content);
                } else {
                    obj["content"] = json!(m.content);
                }

                // 思考模型：带 tool_calls 的 assistant 轮回传 reasoning_content，
                // 避免服务端因缺失而 400。
                if m.role == Role::Assistant
                    && !m.tool_calls.is_empty()
                    && m.reasoning_content.is_some()
                {
                    obj["reasoning_content"] = json!(m.reasoning_content);
                }

                if !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|tc| {
                            json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": tc.arguments,
                                }
                            })
                        })
                        .collect();
                    obj["tool_calls"] = json!(calls);
                }

                if let Some(ref id) = m.tool_call_id {
                    obj["tool_call_id"] = json!(id);
                }
                if let Some(ref name) = m.tool_name {
                    obj["name"] = json!(name);
                }

                obj
            })
            .collect()
    }

    fn build_tools(&self, tools: &[ToolSchema]) -> Value {
        let arr: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                })
            })
            .collect();
        json!(arr)
    }
}

// ── SSE 读取（带重连） ───────────────────────────────────────────────────────

async fn stream_with_reconnect(
    client: &Client,
    base_url: &str,
    api_key: &str,
    body: &Value,
    resp: reqwest::Response,
    tx: &mpsc::Sender<Result<Chunk, ProviderError>>,
) {
    let mut resp = resp;
    for attempt in 0..=MAX_RECONNECTS {
        let (emitted, err) = read_stream(resp, tx).await;
        if err.is_none() {
            return; // 正常结束
        }
        let err = err.expect("err after is_none check");
        if !emitted && attempt < MAX_RECONNECTS {
            // 还没发出任何 token：整体重放
            match retry::send_with_retry(client, base_url, api_key, body).await {
                Ok(new_resp) => {
                    resp = new_resp;
                    continue;
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            }
        }
        let _ = tx.send(Err(err)).await;
        return;
    }
}

/// 读取 SSE 流并把 delta 转成 Chunk；返回 (是否发出过内容, 错误)。
async fn read_stream(
    resp: reqwest::Response,
    tx: &mpsc::Sender<Result<Chunk, ProviderError>>,
) -> (bool, Option<ProviderError>) {
    let byte_stream = resp
        .bytes_stream()
        .map(|r| r.map_err(|e| io::Error::new(io::ErrorKind::Other, e)));
    let async_reader = tokio_util::io::StreamReader::new(byte_stream);
    let mut reader = BufReader::new(async_reader);
    let mut line = String::new();

    let mut emitted = false;
    let mut finish_reason = String::new();
    let mut assembler = ToolCallAssembler::new();

    loop {
        line.clear();
        let read_result = timeout(IDLE_TIMEOUT, reader.read_line(&mut line)).await;
        match read_result {
            Ok(Ok(0)) => break, // EOF
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return (emitted, Some(ProviderError::StreamInterrupted(e))),
            Err(_) => {
                return (
                    emitted,
                    Some(ProviderError::StreamInterrupted(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "stream idle timeout",
                    ))),
                );
            }
        }

        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "data: [DONE]" {
            break;
        }
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };

        let chunk: SseChatResponse = match serde_json::from_str(data) {
            Ok(c) => c,
            Err(e) => {
                // 单行解析失败不中断流，记录原始行便于诊断
                let preview: String = data.chars().take(200).collect();
                tracing::warn!(
                    target: "llm",
                    error = %e,
                    data = %preview,
                    "qwen coding plan sse parse failed, skipping line"
                );
                continue;
            }
        };

        if let Some(choice) = chunk.choices.first() {
            if let Some(ref content) = choice.delta.content {
                if !content.is_empty() {
                    emitted = true;
                    let _ = tx.send(Ok(Chunk::Text(content.clone()))).await;
                }
            }
            if let Some(ref reasoning) = choice.delta.reasoning_content {
                if !reasoning.is_empty() {
                    emitted = true;
                    let _ = tx
                        .send(Ok(Chunk::Reasoning {
                            text: reasoning.clone(),
                            signature: None,
                        }))
                        .await;
                }
            }
            for sse_tc in &choice.delta.tool_calls {
                emitted = true;
                let ev = assembler.push(
                    sse_tc.index,
                    sse_tc.id.as_deref(),
                    sse_tc.function.as_ref().and_then(|f| f.name.as_deref()),
                    sse_tc
                        .function
                        .as_ref()
                        .and_then(|f| f.arguments.as_deref()),
                );
                if ev.started {
                    let _ = tx
                        .send(Ok(Chunk::ToolCallStart {
                            id: ev.id.clone(),
                            name: ev.name.clone(),
                        }))
                        .await;
                }
                if let Some(args) = &ev.args_delta {
                    let _ = tx
                        .send(Ok(Chunk::ToolCallDelta {
                            id: ev.id.clone(),
                            arguments: args.clone(),
                        }))
                        .await;
                }
            }
            if let Some(ref fr) = choice.finish_reason {
                finish_reason = fr.clone();
            }
        }

        // usage 可选（未发送 stream_options 时可能缺失或置 null）
        if let Some(u) = &chunk.usage {
            let cache_hit = u
                .prompt_tokens_details
                .as_ref()
                .and_then(|d| d.cached_tokens)
                .unwrap_or(0);
            let cache_miss = u.prompt_tokens.saturating_sub(cache_hit);
            let reasoning = u
                .completion_tokens_details
                .as_ref()
                .and_then(|d| d.reasoning_tokens)
                .unwrap_or(0);
            tracing::info!(
                target: "llm",
                prompt_tokens = u.prompt_tokens,
                completion_tokens = u.completion_tokens,
                total_tokens = u.total_tokens,
                cache_hit = cache_hit,
                cache_miss = cache_miss,
                reasoning_tokens = reasoning,
                finish_reason = %finish_reason,
                "llm usage (qwen coding plan)"
            );
            let _ = tx
                .send(Ok(Chunk::Usage(Usage {
                    prompt_tokens: u.prompt_tokens,
                    completion_tokens: u.completion_tokens,
                    total_tokens: u.total_tokens,
                    cache_hit_tokens: cache_hit,
                    cache_miss_tokens: cache_miss,
                    reasoning_tokens: reasoning,
                    finish_reason: finish_reason.clone(),
                })))
                .await;
        }
    }

    for call in assembler.finish() {
        let _ = tx.send(Ok(Chunk::ToolCallComplete(call))).await;
    }

    (emitted, None)
}

// ── SSE 事件类型（自包含，容忍百炼的字段差异） ─────────────────────────────

#[derive(Debug, Deserialize)]
struct SseChatResponse {
    choices: Vec<SseChoice>,
    #[serde(default)]
    usage: Option<SseUsage>,
}

#[derive(Debug, Deserialize)]
struct SseChoice {
    #[allow(dead_code)]
    index: u32,
    delta: SseDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct SseDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<SseToolCall>,
}

#[derive(Debug, Deserialize)]
struct SseToolCall {
    /// OpenAI 规范要求 index 恒等于所属槽；百炼/Qwen 系可能省略或漂移，
    /// 因此允许缺失，由 ToolCallAssembler 兜底归并。
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    id: Option<String>,
    #[serde(rename = "function", default)]
    function: Option<SseFunction>,
}

#[derive(Debug, Default, Deserialize)]
struct SseFunction {
    #[serde(default)]
    name: Option<String>,
    /// arguments 规范上是 JSON 字符串；个别网关直接返回对象，统一转字符串。
    #[serde(default, deserialize_with = "de_args_to_string")]
    arguments: Option<String>,
}

fn de_args_to_string<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Null => None,
        Value::String(s) => Some(s),
        other => Some(other.to_string()),
    })
}

#[derive(Debug, Deserialize)]
struct SseUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
    #[serde(default)]
    prompt_tokens_details: Option<SsePromptTokenDetails>,
    #[serde(default)]
    completion_tokens_details: Option<SseCompletionTokenDetails>,
}

#[derive(Debug, Deserialize)]
struct SsePromptTokenDetails {
    #[serde(default)]
    cached_tokens: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct SseCompletionTokenDetails {
    #[serde(default)]
    reasoning_tokens: Option<u32>,
}

// ── ToolCall 累积器（兼容阿里系增量差异） ───────────────────────────────────

#[derive(Default, Debug)]
struct ToolCallAcc {
    id: String,
    name: String,
    args: String,
}

struct ToolCallEvent {
    /// 该槽首次拿到 id（此前无 id）→ 应发 ToolCallStart。
    started: bool,
    id: String,
    name: String,
    args_delta: Option<String>,
}

/// 流式 tool_calls 增量组装器，兼容 OpenAI / DeepSeek / 百炼 Coding Plan：
/// - OpenAI/DeepSeek：首片给出 id + function.name，index 恒定，arguments 分片增量；
/// - 百炼 Coding Plan（Qwen 系）：可能整体省略 id，续写片不带 id/name，index 缺失或漂移。
///
/// 归属规则（与 lobehub / langchain 对 Qwen 的处理一致）：
/// - 携带 id（或首个携带函数名）的片 → 按 index 开新槽，并记为"最近槽"；
/// - 纯续写片 → 优先落到 index 已存在的槽；否则落到"最近槽"，避免分片与静默丢弃。
struct ToolCallAssembler {
    slots: HashMap<usize, ToolCallAcc>,
    order: Vec<usize>,
    last_index: Option<usize>,
}

impl ToolCallAssembler {
    fn new() -> Self {
        Self {
            slots: HashMap::new(),
            order: Vec::new(),
            last_index: None,
        }
    }

    fn push(
        &mut self,
        index: Option<usize>,
        id: Option<&str>,
        name: Option<&str>,
        args: Option<&str>,
    ) -> ToolCallEvent {
        let has_id = id.is_some_and(|s| !s.is_empty());
        let has_name = name.is_some_and(|s| !s.is_empty());
        let idx = index.unwrap_or(self.last_index.unwrap_or(0));
        let key = if has_id || has_name {
            // 开新槽（并刷新"最近槽"）
            self.last_index = Some(idx);
            idx
        } else if index.is_some() && self.slots.contains_key(&idx) {
            // 服务端给了 index 且该槽已存在 → 尊重服务端的归属
            idx
        } else if let Some(li) = self.last_index {
            // 纯续写片（无 id/name、index 归属不上）→ 落到最近打开的槽
            li
        } else {
            idx
        };

        let acc = self.slots.entry(key).or_insert_with(|| {
            self.order.push(key);
            ToolCallAcc::default()
        });

        let started = if let Some(id) = id {
            if !id.is_empty() && acc.id.is_empty() {
                acc.id = id.to_string();
                true
            } else {
                false
            }
        } else {
            false
        };
        if let Some(n) = name {
            if !n.is_empty() {
                acc.name = n.to_string();
            }
        }
        let args_delta = if let Some(a) = args {
            if a.is_empty() {
                None
            } else {
                acc.args.push_str(a);
                Some(a.to_string())
            }
        } else {
            None
        };

        ToolCallEvent {
            started,
            id: acc.id.clone(),
            name: acc.name.clone(),
            args_delta,
        }
    }

    /// 流结束：按首见顺序输出完整 ToolCall。
    /// id 缺失的槽合成 `call_{槽位}`；始终没有函数名的调用无法执行，跳过并留 warn。
    fn finish(&mut self) -> Vec<ToolCall> {
        let mut out = Vec::new();
        for key in std::mem::take(&mut self.order) {
            let Some(acc) = self.slots.remove(&key) else {
                continue;
            };
            if acc.name.is_empty() {
                tracing::warn!(
                    target: "llm",
                    index = key,
                    args_len = acc.args.len(),
                    "qwen coding plan: tool call completed without a function name, skipping"
                );
                continue;
            }
            let id = if acc.id.is_empty() {
                let id = format!("call_{key}");
                tracing::warn!(
                    target: "llm",
                    tool_name = %acc.name,
                    synthesized_id = %id,
                    "qwen coding plan: server omitted tool_call id, synthesized one"
                );
                id
            } else {
                acc.id.clone()
            };
            out.push(ToolCall {
                id,
                name: acc.name.clone(),
                arguments: acc.args.clone(),
                diff: String::new(),
                added: 0,
                removed: 0,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// OpenAI/DeepSeek 标准形态：id + name 首片给出，index 恒定，arguments 分片增量。
    #[test]
    fn assembles_incremental_arguments_with_id() {
        let mut a = ToolCallAssembler::new();
        let ev = a.push(
            Some(0),
            Some("call_1"),
            Some("read_book"),
            Some("{\"book\":"),
        );
        assert!(ev.started, "首个带 id 的片应发 ToolCallStart");
        a.push(Some(0), None, None, Some("\"高等数学\"}"));
        let calls = a.finish();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "read_book");
        assert_eq!(calls[0].arguments, "{\"book\":\"高等数学\"}");
    }

    /// 百炼 Coding Plan 可能整体省略 id：必须合成 id 而不是静默丢弃，
    /// 否则 Agent 收不到 ToolCallComplete，回合在"要读书"文本后结束。
    #[test]
    fn synthesizes_id_when_server_omits_it() {
        let mut a = ToolCallAssembler::new();
        a.push(Some(0), None, Some("read_book"), Some("{\"page\":"));
        a.push(Some(0), None, None, Some("42}"));
        let calls = a.finish();
        assert_eq!(calls.len(), 1, "省略 id 的调用不应被丢弃");
        assert_eq!(calls[0].id, "call_0");
        assert_eq!(calls[0].name, "read_book");
        assert_eq!(calls[0].arguments, "{\"page\":42}");
    }

    /// Qwen 系续写片的 index 会漂移（0→1→2）且不带 id/name：
    /// 必须落到最近打开的槽，避免参数被分片成多个残缺调用。
    #[test]
    fn routes_idless_continuation_to_last_open_slot_when_index_changes() {
        let mut a = ToolCallAssembler::new();
        a.push(
            Some(0),
            Some("call_1"),
            Some("search_book"),
            Some("{\"book\":\"x\","),
        );
        a.push(Some(1), None, None, Some("\"query\":\"group\","));
        a.push(Some(2), None, None, Some("\"max_results\":5}"));
        let calls = a.finish();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "search_book");
        assert_eq!(
            calls[0].arguments,
            "{\"book\":\"x\",\"query\":\"group\",\"max_results\":5}"
        );
    }

    /// 并行多调用 + 恒定 index：各自按 index 归属，互不串扰。
    #[test]
    fn keeps_parallel_calls_separate_by_index() {
        let mut a = ToolCallAssembler::new();
        a.push(Some(0), Some("c0"), Some("read_book"), Some("{\"page\":1"));
        a.push(
            Some(1),
            Some("c1"),
            Some("search_book"),
            Some("{\"query\":\"g\""),
        );
        a.push(Some(0), None, None, Some("}"));
        a.push(Some(1), None, None, Some("}"));
        let calls = a.finish();
        assert_eq!(calls.len(), 2);
        let r = calls.iter().find(|c| c.name == "read_book").unwrap();
        assert_eq!(r.id, "c0");
        assert_eq!(r.arguments, "{\"page\":1}");
        let s = calls.iter().find(|c| c.name == "search_book").unwrap();
        assert_eq!(s.id, "c1");
        assert_eq!(s.arguments, "{\"query\":\"g\"}");
    }

    /// 始终没收到函数名的调用无法执行，跳过并留日志。
    #[test]
    fn skips_call_without_function_name() {
        let mut a = ToolCallAssembler::new();
        a.push(Some(0), Some("c0"), None, Some("{}"));
        assert!(a.finish().is_empty());
    }

    /// arguments 字段可能以 JSON 对象而非字符串返回：统一转成 JSON 字符串。
    #[test]
    fn parses_arguments_object_into_string() {
        let delta: SseDelta = serde_json::from_value(json!({
            "tool_calls": [{
                "index": 0,
                "id": "c0",
                "function": {"name": "read_book", "arguments": {"page": 42}}
            }]
        }))
        .unwrap();
        assert_eq!(delta.tool_calls.len(), 1);
        let tc = &delta.tool_calls[0];
        assert_eq!(
            tc.function.as_ref().unwrap().name.as_deref(),
            Some("read_book")
        );
        assert_eq!(
            tc.function.as_ref().unwrap().arguments.as_deref(),
            Some("{\"page\":42}")
        );
    }

    /// Coding Plan 请求体：不包含 stream_options/thinking 等未知参数。
    #[test]
    fn request_body_omits_stream_options_and_thinking() {
        let p = QwenCodingPlanProvider::new(
            "t".into(),
            "https://coding.dashscope.aliyuncs.com/v1".into(),
            "qwen3-coder-plus".into(),
            "k".into(),
            false,
            None,
        )
        .unwrap();
        let req = Request {
            messages: vec![Message {
                role: Role::User,
                content: Some("hi".into()),
                ..Default::default()
            }],
            tools: vec![],
            temperature: 0.3,
            max_tokens: 4096,
        };
        let body = p.build_request_body(&req);
        assert_eq!(body["model"], "qwen3-coder-plus");
        assert!(
            body.get("stream_options").is_none(),
            "不应发送 stream_options"
        );
        assert!(body.get("thinking").is_none(), "不应发送 thinking");
        assert!(
            body.get("reasoning_effort").is_none(),
            "不应发送 reasoning_effort"
        );
        assert!(body.get("tools").is_none(), "空 tools 不发送");
    }
}
