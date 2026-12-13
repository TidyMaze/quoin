//! Provider abstraction + shared HTTP (timeouts, cancel, retry only on 429/5xx).
use crate::error::{AiError, Result};
use crate::payload::ApprovedPayload;
use crate::secret::{scrub, Secret};
use async_trait::async_trait;
use reqwest::header::HeaderMap;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProviderKind {
    Anthropic,
    OpenAi,
}
impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::OpenAi => "openai",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: usize,
    pub base_delay: Duration,
}
impl Default for RetryPolicy {
    fn default() -> Self {
        Self { max_retries: 3, base_delay: Duration::from_millis(800) }
    }
}

/// Provider-neutral request, built from an approved payload only.
#[derive(Debug, Clone)]
pub struct Request {
    pub system: String,
    pub user: String,
    pub schema: Option<Value>,
    pub max_output_tokens: u32,
}
impl Request {
    pub fn from_payload(p: &crate::payload::Payload, max_output_tokens: u32) -> Self {
        Request { system: p.system().into(), user: p.user().into(), schema: p.response_schema().cloned(), max_output_tokens }
    }
    pub fn from_approved(a: &ApprovedPayload, max_output_tokens: u32) -> Self {
        Self::from_payload(a.payload(), max_output_tokens)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Completion {
    /// What the model said, as is (with placeholders).
    pub text: String,
    pub usage: Usage,
    /// The model that ACTUALLY answered, as reported by the provider (may differ from the requested one on fallback).
    pub model: Option<String>,
    /// True when the provider reports that a fallback model answered.
    pub fallback_used: bool,
    // ---- filled by the client
    pub requested_model: String,
    /// `text` with placeholders mapped back locally (JSON-safe). Use this for parsing and display.
    pub local_text: String,
    /// Number of placeholders mapped back: show "(unmasked locally)" when > 0.
    pub unmasked: usize,
    pub est_cost_usd: f64,
    /// Priced with the actual model's price (else the requested model's). None if no price is known.
    pub actual_cost_usd: Option<f64>,
    pub request_id: String,
}

/// Per-call controls: cancellation and the hook called before EVERY outbound attempt (sent log).
pub struct Control {
    pub cancel: CancellationToken,
    pub on_attempt: Arc<dyn Fn(usize, usize) -> Result<()> + Send + Sync>,
    pub retry: RetryPolicy,
}

#[async_trait]
pub trait Provider: Send + Sync + std::fmt::Debug {
    fn kind(&self) -> ProviderKind;
    fn model(&self) -> &str;
    /// The exact JSON body that would be sent (inspectable before any network call).
    fn build_body(&self, req: &Request) -> Value;
    /// Stream the completion; `sink` gets each text delta as it arrives.
    async fn complete(
        &self,
        req: &Request,
        key: &Secret,
        ctl: &Control,
        sink: &mut (dyn for<'x> FnMut(&'x str) + Send),
    ) -> Result<Completion>;
}

/// POST with retry on 429/5xx only. Returns the successful (2xx) response.
pub(crate) async fn post_with_retry(
    http: &reqwest::Client,
    url: &str,
    headers: HeaderMap,
    body: Vec<u8>,
    ctl: &Control,
    key: &Secret,
) -> Result<reqwest::Response> {
    let mut attempt = 0usize;
    loop {
        (ctl.on_attempt)(attempt + 1, body.len())?;
        let fut = http.post(url).headers(headers.clone()).body(body.clone()).send();
        let resp = tokio::select! {
            _ = ctl.cancel.cancelled() => return Err(AiError::Cancelled),
            r = fut => r,
        };
        let resp = match resp {
            Ok(r) => r,
            Err(e) if e.is_timeout() => return Err(AiError::Timeout),
            Err(e) => return Err(AiError::Network(scrub(&without_url(&e), key.expose()))),
        };
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let retryable = status.as_u16() == 429 || status.is_server_error();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|s| Duration::from_secs(s.min(30)));
        if retryable && attempt < ctl.retry.max_retries {
            let delay = retry_after.unwrap_or(ctl.retry.base_delay * 2u32.pow(attempt as u32));
            tokio::select! {
                _ = ctl.cancel.cancelled() => return Err(AiError::Cancelled),
                _ = tokio::time::sleep(delay) => {}
            }
            attempt += 1;
            continue;
        }
        let text = tokio::select! {
            _ = ctl.cancel.cancelled() => return Err(AiError::Cancelled),
            t = resp.text() => t.unwrap_or_default(),
        };
        return Err(AiError::Http { status: status.as_u16(), message: scrub(&error_message(&text), key.expose()) });
    }
}

fn without_url(e: &reqwest::Error) -> String {
    e.to_string()
}

fn error_message(body: &str) -> String {
    let m = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(String::from))
        .unwrap_or_else(|| body.to_string());
    m.chars().take(300).collect()
}

/// Read an SSE response, calling `on_event(event, data)`; stops on cancel. `on_event` returns Ok(true) to stop.
pub(crate) async fn read_sse(
    resp: reqwest::Response,
    ctl: &Control,
    mut on_event: impl FnMut(crate::sse::SseEvent) -> Result<bool>,
) -> Result<()> {
    use futures_util::StreamExt;
    let mut dec = crate::sse::SseDecoder::default();
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = ctl.cancel.cancelled() => return Err(AiError::Cancelled),
            n = stream.next() => n,
        };
        match next {
            None => return Ok(()),
            Some(Err(e)) if e.is_timeout() => return Err(AiError::Timeout),
            Some(Err(e)) => return Err(AiError::Network(without_url(&e))),
            Some(Ok(bytes)) => {
                for ev in dec.push(&bytes) {
                    if on_event(ev)? {
                        return Ok(());
                    }
                }
            }
        }
    }
}

pub(crate) fn build_http(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(timeout)
        .read_timeout(timeout)
        .build()
        .map_err(|e| AiError::Network(e.to_string()))
}
