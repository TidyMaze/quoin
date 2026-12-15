//! OpenAI Responses API (POST /v1/responses, stream, text.format json_schema). Shape from OpenAI docs (looked up 2026-12-13); not run against the real API.
use crate::error::{AiError, Result};
use crate::provider::*;
use crate::secret::Secret;
use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{json, Value};

/// Balanced-cost default (owner/lead decision 2026-12-13); id checked on https://developers.openai.com/api/docs/models/gpt-6.2-sol. Configurable.
pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
pub const DEFAULT_BASE: &str = "https://api.openai.com";

#[derive(Debug)]
pub struct OpenAi {
    base: String,
    model: String,
    http: reqwest::Client,
}

impl OpenAi {
    pub fn new(base: Option<&str>, model: Option<&str>, http: reqwest::Client) -> Self {
        Self { base: base.unwrap_or(DEFAULT_BASE).trim_end_matches('/').into(), model: model.unwrap_or(DEFAULT_MODEL).into(), http }
    }
}

#[async_trait]
impl Provider for OpenAi {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAi
    }
    fn model(&self) -> &str {
        &self.model
    }
    fn build_body(&self, req: &Request) -> Value {
        let mut b = json!({
            "model": self.model,
            "instructions": req.system,
            "input": req.user,
            "stream": true,
            "store": false,
            "max_output_tokens": req.max_output_tokens,
        });
        if let Some(s) = &req.schema {
            b["text"] = json!({"format": {"type": "json_schema", "name": "result", "schema": s, "strict": true}});
        }
        b
    }

    async fn complete(
        &self,
        req: &Request,
        key: &Secret,
        ctl: &Control,
        sink: &mut (dyn for<'x> FnMut(&'x str) + Send),
    ) -> Result<Completion> {
        let body = serde_json::to_vec(&self.build_body(req)).map_err(|e| AiError::Network(e.to_string()))?;
        let mut h = HeaderMap::new();
        let mut a = HeaderValue::from_str(&format!("Bearer {}", key.expose()))
            .map_err(|_| AiError::KeyStore("key has invalid characters".into()))?;
        a.set_sensitive(true);
        h.insert("authorization", a);
        h.insert("content-type", HeaderValue::from_static("application/json"));
        let resp = post_with_retry(&self.http, &format!("{}/v1/responses", self.base), h, body, ctl, key).await?;
        let mut text = String::new();
        let mut usage = Usage::default();
        let mut done = false;
        let mut model: Option<String> = None;
        read_sse(resp, ctl, |ev| {
            let v: Value = serde_json::from_str(&ev.data).map_err(|e| AiError::Malformed(format!("bad SSE JSON: {e}")))?;
            match v["type"].as_str() {
                Some("response.output_text.delta") => {
                    if let Some(t) = v["delta"].as_str() {
                        let t = t.to_string();
                        text.push_str(&t);
                        sink(&t);
                    }
                }
                Some("response.refusal.delta") | Some("response.refusal.done") => {
                    return Err(AiError::Refused("model refusal".into()));
                }
                Some("response.incomplete") => return Err(AiError::Truncated("response incomplete".into())),
                Some("response.failed") | Some("error") => {
                    let m = v["response"]["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("stream error");
                    return Err(AiError::Http { status: 0, message: crate::secret::scrub(m, key.expose()) });
                }
                Some("response.completed") => {
                    model = v["response"]["model"].as_str().map(String::from);
                    usage.input_tokens = v["response"]["usage"]["input_tokens"].as_u64().unwrap_or(0);
                    usage.output_tokens = v["response"]["usage"]["output_tokens"].as_u64().unwrap_or(0);
                    done = true;
                    return Ok(true);
                }
                _ => {}
            }
            Ok(false)
        })
        .await?;
        if !done {
            return Err(AiError::Truncated("stream ended before response.completed".into()));
        }
        Ok(Completion { text, usage, model, fallback_used: false, ..Default::default() })
    }
}
