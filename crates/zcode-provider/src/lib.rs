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
}
impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            tools: vec![],
            temperature: 0.2,
            max_tokens: 4096,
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
    messages.iter().map(|m| {
        let mut o = serde_json::json!({"role": m.role.as_str(), "content": m.content});
        if !m.tool_calls.is_empty() {
            o["tool_calls"] = Value::Array(m.tool_calls.iter().map(|tc| serde_json::json!({"id": tc.id, "type": "function", "function": {"name": tc.name, "arguments": tc.arguments.to_string()}})).collect());
        }
        if let Some(id) = &m.tool_call_id { o["tool_call_id"] = Value::String(id.clone()); }
        if let Some(n) = &m.name { if m.role == zcode_core::Role::Tool { /* tool messages use name optionally */ let _ = n; } }
        o
    }).collect()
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
        let mut body = serde_json::json!({"model": req.model, "messages": openai_messages(&req.messages), "stream": true, "temperature": req.temperature, "max_tokens": req.max_tokens});
        if !req.tools.is_empty() {
            body["tools"] = Value::Array(openai_tools(&req.tools));
        }
        let mut request = self
            .client
            .post(self.url("/chat/completions"))
            .header("content-type", "application/json")
            .json(&body);
        if !self.api_key.is_empty() {
            request = request.bearer_auth(&self.api_key);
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
    #[test]
    fn openai_msg_shape() {
        let v = openai_messages(&[Message::user("hi")]);
        assert_eq!(v[0]["role"], "user");
    }
}
