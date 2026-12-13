//! Anthropic Messages API over raw HTTP (no official Rust SDK). Streaming SSE, structured output via output_config.format.
use crate::error::{AiError, Result};
use crate::provider::*;
use crate::secret::Secret;
use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_BASE: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

#[derive(Debug)]
pub struct Anthropic {
    base: String,
    model: String,
    fallbacks: bool,
    http: reqwest::Client,
}

impl Anthropic {
    pub fn new(base: Option<&str>, model: Option<&str>, fallbacks: bool, http: reqwest::Client) -> Self {
        Self {
            base: base.unwrap_or(DEFAULT_BASE).trim_end_matches('/').into(),
            model: model.unwrap_or(DEFAULT_MODEL).into(),
            fallbacks,
            http,
        }
    }
}

#[async_trait]
impl Provider for Anthropic {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }
    fn model(&self) -> &str {
        &self.model
    }
    fn build_body(&self, req: &Request) -> Value {
        let mut b = json!({
            "model": self.model,
            "max_tokens": req.max_output_tokens,
            "stream": true,
            "system": req.system,
            "messages": [{"role": "user", "content": req.user}],
        });
        if let Some(s) = &req.schema {
            b["output_config"] = json!({"format": {"type": "json_schema", "schema": s}});
        }
        if self.fallbacks {
            b["fallbacks"] = json!("default");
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
        let mut k = HeaderValue::from_str(key.expose()).map_err(|_| AiError::KeyStore("key has invalid characters".into()))?;
        k.set_sensitive(true);
        h.insert("x-api-key", k);
        h.insert("anthropic-version", HeaderValue::from_static(API_VERSION));
        h.insert("content-type", HeaderValue::from_static("application/json"));
        if self.fallbacks {
            h.insert("anthropic-beta", HeaderValue::from_static(FALLBACK_BETA));
        }
        let resp = post_with_retry(&self.http, &format!("{}/v1/messages", self.base), h, body, ctl, key).await?;
        let mut text = String::new();
        let mut usage = Usage::default();
        let mut stop: Option<String> = None;
        let mut model: Option<String> = None;
        let mut fallback = false;
        read_sse(resp, ctl, |ev| {
            let v: Value = serde_json::from_str(&ev.data).map_err(|e| AiError::Malformed(format!("bad SSE JSON: {e}")))?;
            match v["type"].as_str() {
                Some("message_start") => {
                    usage.input_tokens = v["message"]["usage"]["input_tokens"].as_u64().unwrap_or(0);
                    model = v["message"]["model"].as_str().map(String::from);
                }
                Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
                    if let Some(t) = v["delta"]["text"].as_str() {
                        let t = t.to_string();
                        text.push_str(&t);
                        sink(&t);
                    }
                }
                Some("message_delta") => {
                    if let Some(s) = v["delta"]["stop_reason"].as_str() {
                        stop = Some(s.to_string());
                    }
                    if let Some(o) = v["usage"]["output_tokens"].as_u64() {
                        usage.output_tokens = o;
                    }
                    if let Some(its) = v["usage"]["iterations"].as_array() {
                        for it in its.iter().filter(|i| i["type"] == "fallback_message") {
                            fallback = true;
                            if let Some(m) = it["model"].as_str() {
                                model = Some(m.to_string());
                            }
                        }
                    }
                }
                Some("error") => {
                    let m = v["error"]["message"].as_str().unwrap_or("stream error");
                    return Err(AiError::Http { status: 0, message: crate::secret::scrub(m, key.expose()) });
                }
                _ => {}
            }
            Ok(v["type"] == "message_stop")
        })
        .await?;
        match stop.as_deref() {
            Some("refusal") => Err(AiError::Refused("stop_reason refusal".into())),
            Some("max_tokens") => Err(AiError::Truncated("max_tokens reached".into())),
            Some(_) => {
                let fallback_used = fallback || model.as_deref().is_some_and(|m| m != self.model);
                Ok(Completion { text, usage, model, fallback_used, ..Default::default() })
            }
            None => Err(AiError::Truncated("stream ended without a stop reason".into())),
        }
    }
}
