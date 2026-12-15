pub mod credentials;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;
use tokio::sync::mpsc;
use zcode_core::{Message, ToolCall, ToolSpec, Usage};

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("provider http error: {0}")]
    Http(String),
    #[error("provider io error: {0}")]
    Io(String),
    #[error("provider response parse error: {0}")]
    Parse(String),
    #[error("provider auth error: {0}")]
    Auth(String),
}
pub type Result<T> = std::result::Result<T, ProviderError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub tools: Vec<ToolSpec>,
    #[serde(default)]
    pub temperature: f32,
    #[serde(default)]
    pub max_tokens: u32,
    /// OpenAI-compatible reasoning effort passthrough (ignored by Anthropic).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    /// OpenAI-compatible response format ("json_object" / "text").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_format: Option<String>,
    /// Data-URL images attached to the latest user turn (transient: never
    /// persisted in session history). Serializers attach them to the last
    /// user message as multimodal content parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}
impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            tools: vec![],
            temperature: 0.2,
            max_tokens: 4096,
            reasoning_effort: None,
            response_format: None,
            images: vec![],
        }
    }
}

#[derive(Debug, Clone)]
pub enum StreamChunk {
    TextDelta(String),
    ToolCallDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        arguments_fragment: String,
    },
}

#[derive(Debug, Clone)]
pub struct ProviderResponse {
    pub message: Message,
    pub usage: Usage,
    pub finish_reason: String,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn name(&self) -> &str;
    fn supports_tools(&self) -> bool {
        true
    }
    /// Approximate context budget in characters for a model id.
    fn context_chars_for_model(&self, _model: &str) -> usize {
        640_000
    }
    async fn stream(
        &self,
        req: ChatRequest,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<ProviderResponse>;
    async fn list_models(&self) -> Result<Vec<String>> {
        Ok(vec![])
    }
    /// Non-streaming convenience wrapper (deltas are discarded).
    async fn complete(&self, req: ChatRequest) -> Result<ProviderResponse> {
        let (tx, _rx) = mpsc::channel(1024);
        self.stream(req, tx).await
    }
    /// Cheap liveness probe (model listing where supported).
    async fn health(&self) -> Result<HealthStatus> {
        match self.list_models().await {
            Ok(models) => Ok(HealthStatus {
                ok: true,
                detail: format!("{} models", models.len()),
                models,
            }),
            Err(e) => Ok(HealthStatus {
                ok: false,
                detail: e.to_string(),
                models: vec![],
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HealthStatus {
    pub ok: bool,
    pub detail: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ScriptedResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}
impl ScriptedResponse {
    pub fn text(t: impl Into<String>) -> Self {
        Self {
            text: t.into(),
            tool_calls: vec![],
            usage: Usage {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
            },
        }
    }
    pub fn tool(tc: ToolCall) -> Self {
        Self {
            text: String::new(),
            tool_calls: vec![tc],
            usage: Usage {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
            },
        }
    }
}

/// Deterministic offline provider used in tests and `--provider mock`.
/// Its first scripted response is returned unless the last message is a tool
/// result, in which case the next scripted response is used. When the script
/// is exhausted it echoes the last user message, so interactive use still works.
#[derive(Default)]
pub struct MockProvider {
    script: Mutex<Vec<ScriptedResponse>>,
    calls: Mutex<usize>,
}
impl MockProvider {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_script(script: Vec<ScriptedResponse>) -> Self {
        Self {
            script: Mutex::new(script),
            calls: Mutex::new(0),
        }
    }
    pub fn call_count(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}
#[async_trait]
impl ModelProvider for MockProvider {
    fn name(&self) -> &str {
        "mock"
    }
    async fn stream(
        &self,
        req: ChatRequest,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<ProviderResponse> {
        {
            let mut c = self.calls.lock().unwrap();
            *c += 1;
        }
        let scripted = {
            let mut s = self.script.lock().unwrap();
            if s.is_empty() {
                None
            } else {
                Some(s.remove(0))
            }
        };
        let (text, tool_calls, usage) = if let Some(scr) = scripted {
            (scr.text.clone(), scr.tool_calls.clone(), scr.usage.clone())
        } else {
            let last_user = req
                .messages
                .iter()
                .rev()
                .find(|m| matches!(m.role, zcode_core::Role::User))
                .map(|m| m.content.clone())
                .unwrap_or_default();
            let last_tool = req
                .messages
                .iter()
                .rev()
                .find(|m| matches!(m.role, zcode_core::Role::Tool))
                .map(|m| m.content.clone());
            let text = if let Some(tr) = last_tool {
                format!("Tool result: {tr}\nDone.")
            } else {
                format!("Mock response: {last_user}")
            };
            (
                text,
                vec![],
                Usage {
                    prompt_tokens: 10,
                    completion_tokens: 5,
                    total_tokens: 15,
                },
            )
        };
        if !text.is_empty() {
            // emit in two deltas to exercise streaming aggregation
            let mid = text.len() / 2;
            let (a, b) = text.split_at(mid);
            let _ = tx.send(StreamChunk::TextDelta(a.to_string())).await;
            let _ = tx.send(StreamChunk::TextDelta(b.to_string())).await;
        }
        for (i, tc) in tool_calls.iter().enumerate() {
            let _ = tx
                .send(StreamChunk::ToolCallDelta {
                    index: i,
                    id: Some(tc.id.clone()),
                    name: Some(tc.name.clone()),
                    arguments_fragment: tc.arguments.to_string(),
                })
                .await;
        }
        let mut msg = Message::new(zcode_core::Role::Assistant, text.clone());
        msg.tool_calls = tool_calls.clone();
        msg.usage = Some(usage.clone());
        Ok(ProviderResponse {
            message: msg,
            usage,
            finish_reason: if tool_calls.is_empty() {
                "stop".into()
            } else {
                "tool_calls".into()
            },
        })
    }
    async fn list_models(&self) -> Result<Vec<String>> {
        Ok(vec!["mock-1".into(), "mock-echo".into()])
    }
}

pub fn build_provider(
    kind: zcode_core::ProviderKind,
    base_url: &str,
    api_key: Option<String>,
    timeout_secs: u64,
) -> std::sync::Arc<dyn ModelProvider> {
    match kind {
        zcode_core::ProviderKind::OpenAi => std::sync::Arc::new(OpenAiCompatibleProvider::new(
            if base_url.is_empty() {
                zcode_core::ProviderKind::OpenAi.default_base_url()
            } else {
                base_url
            },
            api_key.unwrap_or_default(),
            timeout_secs,
        )),
        zcode_core::ProviderKind::Anthropic => std::sync::Arc::new(AnthropicProvider::new(
            if base_url.is_empty() {
                zcode_core::ProviderKind::Anthropic.default_base_url()
            } else {
                base_url
            },
            api_key.unwrap_or_default(),
            timeout_secs,
        )),
        zcode_core::ProviderKind::Mock => std::sync::Arc::new(MockProvider::new()),
    }
}

pub fn openai_messages(messages: &[Message]) -> Vec<Value> {
    openai_messages_with_images(messages, &[])
}

/// Like `openai_messages`, but when `images` (data URLs) are present they are
/// attached as `image_url` parts on the last plain user message.
pub fn openai_messages_with_images(messages: &[Message], images: &[String]) -> Vec<Value> {
    let mut out: Vec<Value> = messages.iter().map(|m| {
        let mut o = serde_json::json!({"role": m.role.as_str(), "content": m.content});
        if !m.tool_calls.is_empty() {
            o["tool_calls"] = Value::Array(m.tool_calls.iter().map(|tc| serde_json::json!({"id": tc.id, "type": "function", "function": {"name": tc.name, "arguments": tc.arguments.to_string()}})).collect());
        }
        if let Some(id) = &m.tool_call_id { o["tool_call_id"] = Value::String(id.clone()); }
        if let Some(n) = &m.name { if m.role == zcode_core::Role::Tool { /* tool messages use name optionally */ let _ = n; } }
        o
    }).collect();
    if !images.is_empty() {
        if let Some(slot) = out.iter_mut().rev().find(|o| {
            o.get("role").and_then(|r| r.as_str()) == Some("user")
                && o.get("tool_calls").is_none()
                && o.get("tool_call_id").is_none()
        }) {
            let text = slot
                .get("content")
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .to_string();
            let mut parts = vec![serde_json::json!({"type": "text", "text": text})];
            for url in images {
                parts.push(serde_json::json!({"type": "image_url", "image_url": {"url": url}}));
            }
            slot["content"] = Value::Array(parts);
        }
    }
    out
}

/// Build an Anthropic image content block from a `data:{mime};base64,{data}`
/// URL. Returns None for malformed input.
pub fn anthropic_image_block(data_url: &str) -> Option<Value> {
    let rest = data_url.strip_prefix("data:")?;
    let (mime, data) = rest.split_once(";base64,")?;
    if mime.is_empty() || data.is_empty() {
        return None;
    }
    Some(
        serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}}),
    )
}
pub fn openai_tools(tools: &[ToolSpec]) -> Vec<Value> {
    tools.iter().map(|t| serde_json::json!({"type":"function","function":{"name":t.name,"description":t.description,"parameters":t.parameters}})).collect()
}

#[derive(Clone)]
pub struct OpenAiCompatibleProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}
impl OpenAiCompatibleProvider {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>, timeout_secs: u64) -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs.max(1)))
            .build()
            .unwrap_or_default();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            client,
        }
    }
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}
#[async_trait]
impl ModelProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &str {
        "openai-compatible"
    }
    async fn stream(
        &self,
        req: ChatRequest,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<ProviderResponse> {
        use futures_util::StreamExt;
        let mut body = serde_json::json!({"model": req.model, "messages": openai_messages_with_images(&req.messages, &req.images), "stream": true, "temperature": req.temperature, "max_tokens": req.max_tokens});
        if !req.tools.is_empty() {
            body["tools"] = Value::Array(openai_tools(&req.tools));
        }
        if let Some(r) = &req.reasoning_effort {
            body["reasoning_effort"] = Value::String(r.clone());
        }
        if let Some(rf) = &req.response_format {
            body["response_format"] = serde_json::json!({"type": rf});
        }
        // One retry on transient transport errors / 429 / 5xx.
        let mut last_err = String::new();
        let mut resp_opt: Option<reqwest::Response> = None;
        for attempt in 0..2 {
            let mut request = self
                .client
                .post(self.url("/chat/completions"))
                .header("content-type", "application/json")
                .json(&body);
            if !self.api_key.is_empty() {
                request = request.bearer_auth(&self.api_key);
            }
            match request.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let retryable = matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504);
                    if retryable && attempt == 0 {
                        last_err = format!("status {status}");
                        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                        continue;
                    }
                    resp_opt = Some(resp);
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    if attempt == 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                        continue;
                    }
                    return Err(ProviderError::Http(last_err));
                }
            }
        }
        let resp = resp_opt.ok_or_else(|| {
            ProviderError::Http(format!("request failed after retry: {last_err}"))
        })?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED
            || resp.status() == reqwest::StatusCode::FORBIDDEN
        {
            return Err(ProviderError::Auth(format!("status {}", resp.status())));
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let s = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Http(format!("status {}: {}", status, s)));
        }
        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let mut text = String::new();
        let mut tool_frags: std::collections::BTreeMap<usize, (String, String, String)> =
            Default::default(); // index -> (id,name,args)
        let mut usage = Usage::default();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ProviderError::Io(e.to_string()))?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buffer.find('\n') {
                let line = buffer[..pos].trim_end().to_string();
                buffer.drain(..=pos);
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if let Some(u) = v.get("usage") {
                    usage.prompt_tokens =
                        u.get("prompt_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                    usage.completion_tokens = u
                        .get("completion_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    usage.total_tokens = usage.prompt_tokens + usage.completion_tokens;
                }
                let Some(delta) = v.pointer("/choices/0/delta") else {
                    continue;
                };
                if let Some(c) = delta.get("content").and_then(|x| x.as_str()) {
                    if !c.is_empty() {
                        text.push_str(c);
                        let _ = tx.send(StreamChunk::TextDelta(c.to_string())).await;
                    }
                }
                if let Some(tcs) = delta.get("tool_calls").and_then(|x| x.as_array()) {
                    for tc in tcs {
                        let idx = tc.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        let id = tc
                            .get("id")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let (name, args) = {
                            let f = tc.get("function");
                            (
                                f.and_then(|f| f.get("name"))
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                f.and_then(|f| f.get("arguments"))
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                            )
                        };
                        let e = tool_frags
                            .entry(idx)
                            .or_insert_with(|| (String::new(), String::new(), String::new()));
                        if !id.is_empty() {
                            e.0 = id.clone();
                        }
                        if !name.is_empty() {
                            e.1 = name.clone();
                        }
                        e.2.push_str(&args);
                        let _ = tx
                            .send(StreamChunk::ToolCallDelta {
                                index: idx,
                                id: if id.is_empty() { None } else { Some(id) },
                                name: if name.is_empty() { None } else { Some(name) },
                                arguments_fragment: args,
                            })
                            .await;
                    }
                }
            }
        }
        let tool_calls: Vec<ToolCall> = tool_frags
            .into_values()
            .map(|(id, name, args)| ToolCall {
                id: if id.is_empty() {
                    zcode_core::new_id()
                } else {
                    id
                },
                name,
                arguments: serde_json::from_str(&args).unwrap_or(Value::Object(Default::default())),
            })
            .collect();
        let mut msg = Message::new(zcode_core::Role::Assistant, text.clone());
        msg.tool_calls = tool_calls.clone();
        msg.usage = Some(usage.clone());
        Ok(ProviderResponse {
            message: msg,
            usage,
            finish_reason: if tool_calls.is_empty() {
                "stop".into()
            } else {
                "tool_calls".into()
            },
        })
    }
    fn context_chars_for_model(&self, model: &str) -> usize {
        let m = model.to_ascii_lowercase();
        if m.contains("gpt-5") || m.contains("o3") || m.contains("o4") {
            1_600_000
        } else if m.contains("gpt-4o") {
            512_000
        } else if m.contains("o1") {
            800_000
        } else {
            256_000
        }
    }
    async fn list_models(&self) -> Result<Vec<String>> {
        let mut r = self.client.get(self.url("/models"));
        if !self.api_key.is_empty() {
            r = r.bearer_auth(&self.api_key);
        }
        let resp = r
            .send()
            .await
            .map_err(|e| ProviderError::Http(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(ProviderError::Http(resp.status().to_string()));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Parse(e.to_string()))?;
        Ok(v.get("data")
            .and_then(|d| d.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.get("id").and_then(|x| x.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[derive(Clone)]
pub struct AnthropicProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}
impl AnthropicProvider {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>, timeout_secs: u64) -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs.max(1)))
            .build()
            .unwrap_or_default();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            client,
        }
    }
}
#[async_trait]
impl ModelProvider for AnthropicProvider {
    fn name(&self) -> &str {
        "anthropic"
    }
    async fn stream(
        &self,
        req: ChatRequest,
        tx: mpsc::Sender<StreamChunk>,
    ) -> Result<ProviderResponse> {
        use futures_util::StreamExt;
        let system: Vec<String> = req
            .messages
            .iter()
            .filter(|m| m.role == zcode_core::Role::System)
            .map(|m| m.content.clone())
            .collect();
        let mut msgs: Vec<Value> = Vec::new();
        for m in req
            .messages
            .iter()
            .filter(|m| m.role != zcode_core::Role::System)
        {
            let role = if m.role == zcode_core::Role::Tool {
                "user"
            } else {
                m.role.as_str()
            };
            let mut content: Vec<Value> = Vec::new();
            if !m.content.is_empty() {
                content.push(serde_json::json!({"type":"text","text":m.content}));
            }
            for tc in &m.tool_calls {
                content.push(serde_json::json!({"type":"tool_use","id":tc.id,"name":tc.name,"input":tc.arguments}));
            }
            if m.role == zcode_core::Role::Tool {
                content = vec![
                    serde_json::json!({"type":"tool_result","tool_use_id": m.tool_call_id.clone().unwrap_or_default(), "content": m.content}),
                ];
            }
            msgs.push(serde_json::json!({"role": role, "content": content}));
        }
        if !req.images.is_empty() {
            if let Some(slot) = msgs
                .iter_mut()
                .rev()
                .find(|o| o.get("role").and_then(|r| r.as_str()) == Some("user"))
            {
                if let Some(content) = slot["content"].as_array_mut() {
                    for url in &req.images {
                        if let Some(block) = anthropic_image_block(url) {
                            content.push(block);
                        }
                    }
                }
            }
        }
        // reasoning_effort/response_format are OpenAI-specific; Anthropic
        // has no direct equivalents in this adapter and they are ignored.
        let _ = (&req.reasoning_effort, &req.response_format);
        let mut body = serde_json::json!({"model": req.model, "messages": msgs, "max_tokens": req.max_tokens, "temperature": req.temperature, "stream": true});
        if !system.is_empty() {
            body["system"] = Value::String(system.join("\n"));
        }
        if !req.tools.is_empty() {
            body["tools"] = Value::Array(req.tools.iter().map(|t| serde_json::json!({"name":t.name,"description":t.description,"input_schema":t.parameters})).collect());
        }
        let mut request = self
            .client
            .post(format!("{}/v1/messages", self.base_url))
            .header("content-type", "application/json")
            .header("anthropic-version", "2023-06-01")
            .json(&body);
        if !self.api_key.is_empty() {
            request = request.header("x-api-key", &self.api_key);
        }
        let resp = request
            .send()
            .await
            .map_err(|e| ProviderError::Http(e.to_string()))?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED
            || resp.status() == reqwest::StatusCode::FORBIDDEN
        {
            return Err(ProviderError::Auth(format!("status {}", resp.status())));
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let s = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Http(format!("status {}: {}", status, s)));
        }
        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let mut text = String::new();
        let mut blocks: std::collections::BTreeMap<usize, ToolCall> = Default::default();
        let mut usage = Usage::default();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| ProviderError::Io(e.to_string()))?;
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buffer.find('\n') {
                let line = buffer[..pos].trim_end().to_string();
                buffer.drain(..=pos);
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let Ok(v) = serde_json::from_str::<Value>(data.trim()) else {
                    continue;
                };
                match v.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                    "content_block_start" => {
                        let idx = v.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        if let Some(cb) = v.get("content_block") {
                            if cb.get("type").and_then(|x| x.as_str()) == Some("tool_use") {
                                blocks.insert(
                                    idx,
                                    ToolCall {
                                        id: cb
                                            .get("id")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("")
                                            .to_string(),
                                        name: cb
                                            .get("name")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("")
                                            .to_string(),
                                        arguments: cb
                                            .get("input")
                                            .cloned()
                                            .unwrap_or(Value::Object(Default::default())),
                                    },
                                );
                            }
                        }
                    }
                    "content_block_delta" => {
                        let idx = v.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                        if let Some(d) = v.get("delta") {
                            if let Some(t) = d.get("text").and_then(|x| x.as_str()) {
                                text.push_str(t);
                                let _ = tx.send(StreamChunk::TextDelta(t.to_string())).await;
                            }
                            if let Some(frag) = d.get("partial_json").and_then(|x| x.as_str()) {
                                // accumulate into a scratch string stored in arguments placeholder; parsed at end via re-read below
                                let tc = blocks.entry(idx).or_insert_with(|| ToolCall {
                                    id: zcode_core::new_id(),
                                    name: String::new(),
                                    arguments: Value::String(String::new()),
                                });
                                {
                                    let cur = if let Value::String(s) = &tc.arguments {
                                        s.clone()
                                    } else {
                                        String::new()
                                    };
                                    tc.arguments = Value::String(format!("{cur}{frag}"));
                                }
                                let _ = tx
                                    .send(StreamChunk::ToolCallDelta {
                                        index: idx,
                                        id: None,
                                        name: None,
                                        arguments_fragment: frag.to_string(),
                                    })
                                    .await;
                            }
                        }
                    }
                    "message_delta" => {
                        if let Some(u) = v.get("usage") {
                            usage.completion_tokens =
                                u.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                        }
                    }
                    "message_start" => {
                        if let Some(u) = v.pointer("/message/usage") {
                            usage.prompt_tokens =
                                u.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                        }
                    }
                    _ => {}
                }
            }
        }
        usage.total_tokens = usage.prompt_tokens + usage.completion_tokens;
        let tool_calls: Vec<ToolCall> = blocks
            .into_values()
            .map(|mut tc| {
                if let Value::String(s) = &tc.arguments {
                    tc.arguments =
                        serde_json::from_str(s).unwrap_or(Value::Object(Default::default()));
                }
                if tc.id.is_empty() {
                    tc.id = zcode_core::new_id();
                }
                tc
            })
            .collect();
        let mut msg = Message::new(zcode_core::Role::Assistant, text);
        msg.tool_calls = tool_calls.clone();
        msg.usage = Some(usage.clone());
        Ok(ProviderResponse {
            message: msg,
            usage,
            finish_reason: if tool_calls.is_empty() {
                "stop".into()
            } else {
                "tool_use".into()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn openai_images_attach_to_last_user_message() {
        let msgs = vec![
            Message::user("first"),
            Message::assistant("reply"),
            Message::user("look at this"),
        ];
        let url = "data:image/png;base64,iVBORw0KGgo=";
        let out = openai_messages_with_images(&msgs, &[url.to_string()]);
        assert_eq!(out[0]["content"], "first");
        assert_eq!(out[1]["content"], "reply");
        let parts = out[2]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "look at this");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], url);
        // No images: plain string content, unchanged legacy shape.
        let out2 = openai_messages_with_images(&msgs, &[]);
        assert_eq!(out2[2]["content"], "look at this");
        // Anthropic block builder.
        let block = anthropic_image_block(url).unwrap();
        assert_eq!(block["type"], "image");
        assert_eq!(block["source"]["media_type"], "image/png");
        assert_eq!(block["source"]["data"], "iVBORw0KGgo=");
        assert!(anthropic_image_block("not-a-data-url").is_none());
    }

    #[tokio::test]
    async fn mock_streams_and_echoes() {
        let p = MockProvider::new();
        let (tx, mut rx) = mpsc::channel(16);
        let req = ChatRequest::new("mock-1", vec![Message::user("hello")]);
        let resp = p.stream(req, tx).await.unwrap();
        let mut s = String::new();
        while let Ok(c) = rx.try_recv() {
            if let StreamChunk::TextDelta(t) = c {
                s.push_str(&t);
            }
        }
        assert!(s.contains("hello"));
        assert_eq!(resp.usage.total_tokens, 15);
        assert_eq!(p.call_count(), 1);
    }
    #[tokio::test]
    async fn openai_retry_and_passthrough_fields() {
        use axum::response::IntoResponse;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc as StdArc;
        let hits = StdArc::new(AtomicUsize::new(0));
        let last_body: StdArc<std::sync::Mutex<Value>> =
            StdArc::new(std::sync::Mutex::new(Value::Null));
        let hits2 = hits.clone();
        let body2 = last_body.clone();
        async fn handler(
            axum::extract::State(state): axum::extract::State<(
                StdArc<AtomicUsize>,
                StdArc<std::sync::Mutex<Value>>,
            )>,
            axum::Json(req): axum::Json<Value>,
        ) -> impl axum::response::IntoResponse {
            let n = state.0.fetch_add(1, Ordering::SeqCst);
            *state.1.lock().unwrap() = req;
            if n == 0 {
                return (axum::http::StatusCode::TOO_MANY_REQUESTS, "rate limited").into_response();
            }
            let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"retried-ok\"}}]}\n\ndata: [DONE]\n\n";
            axum::response::Response::builder()
                .status(200)
                .header("content-type", "text/event-stream")
                .body(axum::body::Body::from(sse))
                .unwrap()
        }
        let app = axum::Router::new()
            .route("/v1/chat/completions", axum::routing::post(handler))
            .with_state((hits2, body2));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let p = OpenAiCompatibleProvider::new(format!("http://{addr}/v1"), "test-key", 10);
        let (tx, mut rx) = mpsc::channel(16);
        let mut req = ChatRequest::new("gpt-4o-mini", vec![Message::user("hi")]);
        req.reasoning_effort = Some("low".into());
        req.response_format = Some("json_object".into());
        let resp = p.stream(req, tx).await.unwrap();
        let mut text = String::new();
        while let Ok(c) = rx.try_recv() {
            if let StreamChunk::TextDelta(t) = c {
                text.push_str(&t);
            }
        }
        assert_eq!(hits.load(Ordering::SeqCst), 2, "one 429 then one success");
        assert!(text.contains("retried-ok"), "text={text}");
        assert_eq!(resp.message.content, "retried-ok");
        let sent = last_body.lock().unwrap().clone();
        assert_eq!(sent["reasoning_effort"], "low");
        assert_eq!(sent["response_format"]["type"], "json_object");
        assert_eq!(p.context_chars_for_model("gpt-4o-mini"), 512_000);
    }
    /// Real-provider round-trip, only when ZCODE_TEST_OPENAI_API_KEY is set.
    /// Skips (passes with a printed notice) when unconfigured — never fakes success.
    #[tokio::test]
    async fn real_openai_roundtrip_if_configured() {
        let Ok(key) = std::env::var("ZCODE_TEST_OPENAI_API_KEY") else {
            eprintln!("skipping real OpenAI test: ZCODE_TEST_OPENAI_API_KEY not set");
            return;
        };
        let base = std::env::var("ZCODE_TEST_OPENAI_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com/v1".into());
        let model =
            std::env::var("ZCODE_TEST_OPENAI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into());
        let p = OpenAiCompatibleProvider::new(base, key, 30);
        let health = p.health().await.expect("health call");
        assert!(health.ok, "provider health failed: {}", health.detail);
        let resp = p
            .complete(ChatRequest::new(
                model,
                vec![Message::user("Reply with: ok")],
            ))
            .await
            .expect("stream/complete");
        assert!(!resp.message.content.trim().is_empty(), "empty response");
    }
    #[tokio::test]
    async fn real_anthropic_roundtrip_if_configured() {
        let Ok(key) = std::env::var("ZCODE_TEST_ANTHROPIC_API_KEY") else {
            eprintln!("skipping real Anthropic test: ZCODE_TEST_ANTHROPIC_API_KEY not set");
            return;
        };
        let base = std::env::var("ZCODE_TEST_ANTHROPIC_BASE_URL")
            .unwrap_or_else(|_| "https://api.anthropic.com".into());
        let model = std::env::var("ZCODE_TEST_ANTHROPIC_MODEL")
            .unwrap_or_else(|_| "claude-3-5-sonnet-latest".into());
        let p = AnthropicProvider::new(base, key, 30);
        let resp = p
            .complete(ChatRequest::new(
                model,
                vec![Message::user("Reply with: ok")],
            ))
            .await
            .expect("complete");
        assert!(!resp.message.content.trim().is_empty(), "empty response");
    }
    #[test]
    fn openai_msg_shape() {
        let v = openai_messages(&[Message::user("hi")]);
        assert_eq!(v[0]["role"], "user");
    }
}
