//! The only way out of the machine. `complete` takes an `ApprovedPayload`; an unapproved `Payload` does not type-check.
use crate::anthropic::Anthropic;
use crate::error::{AiError, Result};
use crate::killswitch::KillSwitch;
use crate::openai::OpenAi;
use crate::payload::{ping_payload, ApprovedPayload, Payload};
use crate::provider::*;
use crate::secret::{KeyStore, KeychainStore};
use crate::prices::PriceTable;
use crate::sentlog::{Entry, ResultEntry, SentLog};
use std::sync::atomic::{AtomicUsize, Ordering};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct AiConfig {
    /// Runtime opt-in. OFF by default: nothing leaves while false.
    pub enabled: bool,
    pub provider: ProviderKind,
    /// None = the provider default (Anthropic: claude-sonnet-5-5).
    pub model: Option<String>,
    /// Override of the API host (tests, proxies). Must be https, or http on a loopback address.
    pub base_url: Option<String>,
    pub max_output_tokens: u32,
    /// Connect timeout and maximum silence while reading.
    pub timeout: Duration,
    pub retry: RetryPolicy,
    /// Anthropic server-side refusal fallback (same provider, other model).
    pub fallbacks: bool,
    /// Hard monthly cap on spend (UTC month; actual cost when known, else the upper-bound estimate). Default 5 USD.
    /// None = no monthly cap.
    pub monthly_cap_usd: Option<f64>,
    /// Optional cap on the estimate of ONE request.
    pub per_request_cap_usd: Option<f64>,
    /// Store the exact text sent in the local sent log (default true; local only, erasable).
    pub log_text: bool,
    /// Dated, user-editable prices. A model without a price is refused while a cap is active.
    pub prices: PriceTable,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: ProviderKind::Anthropic,
            model: None,
            base_url: None,
            max_output_tokens: 4096,
            timeout: Duration::from_secs(60),
            retry: RetryPolicy::default(),
            fallbacks: true,
            monthly_cap_usd: Some(5.0),
            per_request_cap_usd: None,
            log_text: true,
            prices: PriceTable::default(),
        }
    }
}

fn check_endpoint(url: &str) -> Result<()> {
    let ok = url.starts_with("https://")
        || ["http://127.0.0.1", "http://localhost", "http://[::1]"]
            .iter()
            .any(|p| url.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with(':') || r.starts_with('/')));
    if ok { Ok(()) } else { Err(AiError::BadEndpoint(url.to_string())) }
}

pub struct AiClientBuilder {
    cfg: AiConfig,
    keys: Option<Arc<dyn KeyStore>>,
    log: Option<SentLog>,
    kill: Option<KillSwitch>,
}

impl AiClientBuilder {
    pub fn key_store(mut self, k: Arc<dyn KeyStore>) -> Self {
        self.keys = Some(k);
        self
    }
    pub fn sent_log(mut self, l: SentLog) -> Self {
        self.log = Some(l);
        self
    }
    pub fn kill_switch(mut self, k: KillSwitch) -> Self {
        self.kill = Some(k);
        self
    }
    pub fn build(self) -> Result<AiClient> {
        if let Some(u) = &self.cfg.base_url {
            check_endpoint(u)?;
        }
        let log = self.log.ok_or_else(|| AiError::SentLog("a sent log is required".into()))?;
        let http = build_http(self.cfg.timeout)?;
        let c = &self.cfg;
        let provider: Box<dyn Provider> = match c.provider {
            ProviderKind::Anthropic => Box::new(Anthropic::new(c.base_url.as_deref(), c.model.as_deref(), c.fallbacks, http)),
            ProviderKind::OpenAi => Box::new(OpenAi::new(c.base_url.as_deref(), c.model.as_deref(), http)),
        };
        Ok(AiClient {
            cfg: self.cfg,
            provider,
            keys: self.keys.unwrap_or_else(|| Arc::new(KeychainStore)),
            log: Arc::new(log),
            kill: self.kill.unwrap_or_else(KillSwitch::global),
        })
    }
}

pub struct AiClient {
    cfg: AiConfig,
    provider: Box<dyn Provider>,
    keys: Arc<dyn KeyStore>,
    log: Arc<SentLog>,
    kill: KillSwitch,
}

impl std::fmt::Debug for AiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiClient")
            .field("provider", &self.cfg.provider)
            .field("model", &self.provider.model())
            .field("enabled", &self.cfg.enabled)
            .finish_non_exhaustive()
    }
}

impl AiClient {
    pub fn builder(cfg: AiConfig) -> AiClientBuilder {
        AiClientBuilder { cfg, keys: None, log: None, kill: None }
    }
    pub fn config(&self) -> &AiConfig {
        &self.cfg
    }
    pub fn provider_kind(&self) -> ProviderKind {
        self.cfg.provider
    }
    pub fn model(&self) -> &str {
        self.provider.model()
    }
    pub fn estimate(&self, p: &Payload) -> crate::cost::Estimate {
        crate::cost::estimate_priced(p, self.cfg.provider, self.provider.model(), self.cfg.max_output_tokens as u64, &self.cfg.prices)
    }
    pub fn sent_log(&self) -> &SentLog {
        &self.log
    }
    pub fn month_spend_usd(&self) -> f64 {
        self.log.month_spend_usd()
    }
    /// The exact JSON body that `complete` would send for this payload (no network).
    pub fn preview_body(&self, p: &Payload) -> Value {
        self.provider.build_body(&Request::from_payload(p, self.cfg.max_output_tokens))
    }
    fn gate(&self) -> Result<()> {
        if self.kill.is_engaged() {
            return Err(AiError::KillSwitch);
        }
        if !self.cfg.enabled {
            return Err(AiError::Disabled);
        }
        Ok(())
    }

    /// Send an APPROVED payload and stream the answer. Nothing leaves unless: opted in, kill switch off,
    /// key present, caps respected, sent log writable (checked again before every attempt).
    pub async fn complete(
        &self,
        approved: ApprovedPayload,
        cancel: &CancellationToken,
        sink: &mut (dyn FnMut(&str) + Send),
    ) -> Result<Completion> {
        self.complete_with(approved, self.cfg.max_output_tokens, cancel, sink).await
    }

    /// Convenience: collect the whole answer.
    pub async fn complete_text(&self, approved: ApprovedPayload, cancel: &CancellationToken) -> Result<Completion> {
        self.complete(approved, cancel, &mut |_| {}).await
    }

    /// "Test the key": ONE tiny request with no user data, only on explicit user action. Logged like any send.
    pub async fn test_key(&self, cancel: &CancellationToken) -> Result<Completion> {
        self.complete_with(ping_payload().approve(), 16, cancel, &mut |_| {}).await
    }

    fn cost_of(&self, model: &str, usage: &Usage) -> Option<f64> {
        let p = self.cfg.prices.get(self.cfg.provider, model)?;
        Some((usage.input_tokens as f64 * p.input_per_mtok + usage.output_tokens as f64 * p.output_per_mtok) / 1e6)
    }

    async fn complete_with(
        &self,
        approved: ApprovedPayload,
        max_out: u32,
        cancel: &CancellationToken,
        sink: &mut (dyn FnMut(&str) + Send),
    ) -> Result<Completion> {
        self.gate()?;
        let key = self
            .keys
            .get(self.cfg.provider)?
            .ok_or_else(|| AiError::NoKey(self.cfg.provider.as_str().to_string()))?;
        let p = approved.payload();
        let (kind, model, task, summary) = (self.cfg.provider, self.provider.model().to_string(), p.task().as_str(), p.summary());
        let est = crate::cost::estimate_priced(p, kind, &model, max_out as u64, &self.cfg.prices);
        let cap_active = self.cfg.monthly_cap_usd.is_some() || self.cfg.per_request_cap_usd.is_some();
        let est_cost = match est.usd_max {
            Some(c) => c,
            None if cap_active => return Err(AiError::Unpriced(model)),
            None => 0.0,
        };
        if let Some(cap) = self.cfg.per_request_cap_usd {
            if est_cost > cap {
                return Err(AiError::RequestCapExceeded { estimate_usd: est_cost, cap_usd: cap });
            }
        }
        let sha = p.sha256();
        let text = self.cfg.log_text.then(|| p.outbound_text());
        let request_id = new_request_id();
        let attempts = Arc::new(AtomicUsize::new(0));
        let (approval, cap) = (approved.approval().as_str(), self.cfg.monthly_cap_usd);
        let (log, kill) = (self.log.clone(), self.kill.clone());
        let ctl = Control {
            cancel: cancel.clone(),
            retry: self.cfg.retry,
            on_attempt: {
                let (attempts, request_id, sha, model, summary) = (attempts.clone(), request_id.clone(), sha.clone(), model.clone(), summary.clone());
                Arc::new(move |attempt, bytes| {
                    // re-check the switch before each (re)try, then log BEFORE the bytes go out
                    if kill.is_engaged() {
                        return Err(AiError::KillSwitch);
                    }
                    let e = Entry {
                        request_id: &request_id, provider: kind.as_str(), model: &model, task, summary: &summary,
                        text: text.as_deref(), sha256: &sha, bytes, attempt, est_tokens_in: est.input_tokens,
                        est_cost_usd: est_cost, approval,
                    };
                    match cap {
                        Some(c) => log.append_capped(&e, c)?,
                        None => log.append(&e)?,
                    }
                    attempts.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            },
        };
        let req = Request { max_output_tokens: max_out, ..Request::from_approved(&approved, max_out) };
        let res = self.provider.complete(&req, &key, &ctl, sink).await;
        let res = res.map(|mut c| {
            let actual_model = c.model.clone().unwrap_or_else(|| model.clone());
            c.actual_cost_usd = self.cost_of(&actual_model, &c.usage).or_else(|| self.cost_of(&model, &c.usage));
            let un = approved.payload().unmask_json(&c.text);
            c.local_text = un.text;
            c.unmasked = un.replaced;
            c.requested_model = model.clone();
            c.est_cost_usd = est_cost;
            c.request_id = request_id.clone();
            c
        });
        if attempts.load(Ordering::SeqCst) > 0 {
            let (status, class) = match &res {
                Ok(_) => ("ok", None),
                Err(AiError::Cancelled) => ("cancelled", Some("cancelled")),
                Err(e) => ("failed", Some(e.class())),
            };
            let ok = res.as_ref().ok();
            let _ = self.log.append_result(&ResultEntry {
                request_id: &request_id,
                status,
                error_class: class,
                model_requested: &model,
                model_actual: ok.and_then(|c| c.model.as_deref()),
                fallback_used: ok.is_some_and(|c| c.fallback_used),
                tokens_in: ok.map(|c| c.usage.input_tokens),
                tokens_out: ok.map(|c| c.usage.output_tokens),
                est_cost_usd: est_cost,
                actual_cost_usd: ok.and_then(|c| c.actual_cost_usd),
                sha256: &sha,
            });
        }
        res
    }
}

fn new_request_id() -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    let t = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    format!("{t:x}-{}", N.fetch_add(1, Ordering::SeqCst))
}
