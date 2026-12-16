//! AI panel state machine (design/ai.md): prepare -> exact PREVIEW -> explicit send -> PROPOSAL -> caller applies (or not).
//! Rendering-free. Nothing is sent by `prepare`; `send` only works from a preview; a proposal is data, never an action.
//! Backend errors, a disabled/kill-switched client, a cancelled request and a proposal that fails local validation all end
//! in `Failed`/`Idle`, never in an applied change.
use quoin_ai::features::{parse_description, parse_regex_proposal, FileDescription, RegexProposal};
use quoin_ai::payload::{ApprovedPayload, Payload};
use quoin_ai::provider::Completion;
use quoin_ai::{AiClient, AiError};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate { pub input_tokens: u64, pub max_output_tokens: u64, pub usd_max: Option<f64> }

/// What the flow needs from the AI layer (the real one wraps `AiClient`; tests use a fake).
pub trait AiBackend: Send + Sync {
    /// Ok when a request could leave (opted in, no kill switch...), else the reason to show on the disabled control.
    fn availability(&self) -> Result<(), String>;
    /// "Anthropic · claude-sonnet-5-5": the identity strip.
    fn label(&self) -> String;
    fn estimate(&self, p: &Payload) -> Estimate;
    /// Blocking; called on a worker thread. Must honour `cancel`.
    fn send(&self, approved: ApprovedPayload, cancel: &CancellationToken) -> Result<Completion, AiError>;
}

/// The real backend: `AiClient` on a small private tokio runtime.
pub struct ClientBackend { client: AiClient, rt: tokio::runtime::Runtime }
impl ClientBackend {
    pub fn new(client: AiClient) -> std::io::Result<ClientBackend> {
        Ok(ClientBackend { client, rt: tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()? })
    }
}
impl AiBackend for ClientBackend {
    fn availability(&self) -> Result<(), String> {
        if !self.client.config().enabled { return Err(crate::i18n::t("ai.off").into()) }
        if quoin_ai::KillSwitch::global().is_engaged() { return Err(crate::i18n::t("ai.kill").into()) }
        Ok(())
    }
    fn label(&self) -> String { format!("{:?} · {}", self.client.provider_kind(), self.client.model()) }
    fn estimate(&self, p: &Payload) -> Estimate { let e = self.client.estimate(p); Estimate { input_tokens: e.input_tokens, max_output_tokens: e.max_output_tokens, usd_max: e.usd_max } }
    fn send(&self, a: ApprovedPayload, cancel: &CancellationToken) -> Result<Completion, AiError> { self.rt.block_on(self.client.complete_text(a, cancel)) }
}

/// What the answer will be checked against (the examples / the real columns), kept next to the payload.
#[derive(Debug, Clone)]
pub enum Request {
    Regex { must_match: Vec<String>, must_not_match: Vec<String> },
    Describe { columns: Vec<String> },
}

#[derive(Debug, Clone)]
pub enum Proposal { Regex(RegexProposal), Describe(FileDescription) }

#[derive(Debug)]
pub enum Phase {
    Idle,
    /// The exact outbound text the user must approve.
    Preview { text: String, bytes: usize, summary: String, estimate: Estimate, label: String },
    Sending,
    Proposal(Proposal),
    Failed(String),
}

type Done = Result<Completion, AiError>;
pub struct AiFlow {
    backend: Arc<dyn AiBackend>,
    phase: Phase,
    pending: Option<(Payload, Request)>,
    running: Option<(Request, Receiver<Done>, CancellationToken)>,
}

impl AiFlow {
    pub fn new(backend: Arc<dyn AiBackend>) -> AiFlow { AiFlow { backend, phase: Phase::Idle, pending: None, running: None } }
    pub fn phase(&self) -> &Phase { &self.phase }
    pub fn label(&self) -> String { self.backend.label() }
    pub fn availability(&self) -> Result<(), String> { self.backend.availability() }

    /// Build the preview. Refused (with the reason) when AI is off; never touches the network.
    pub fn prepare(&mut self, payload: Payload, req: Request) -> Result<(), String> {
        self.backend.availability()?;
        let text = payload.outbound_text();
        self.phase = Phase::Preview { bytes: text.len(), summary: payload.summary(), estimate: self.backend.estimate(&payload), label: self.backend.label(), text };
        self.pending = Some((payload, req));
        Ok(())
    }
    /// The user pressed Send in the preview. Only valid from a preview.
    pub fn send(&mut self) -> Result<(), String> {
        let Phase::Preview { .. } = self.phase else { return Err(crate::i18n::t("ai.nopreview").into()) };
        self.backend.availability()?;
        let (payload, req) = self.pending.take().ok_or_else(|| crate::i18n::t("ai.lost").to_string())?;
        let (tx, rx) = channel();
        let cancel = CancellationToken::new();
        let (b, c) = (self.backend.clone(), cancel.clone());
        let approved = payload.approve();
        std::thread::spawn(move || { let _ = tx.send(b.send(approved, &c)); });
        self.running = Some((req, rx, cancel));
        self.phase = Phase::Sending;
        Ok(())
    }
    pub fn cancel(&mut self) {
        if let Some((_, _, c)) = &self.running { c.cancel() }
        // the worker answers Cancelled; poll() turns that into Idle
    }
    /// Collect the answer if it arrived. True when the phase changed.
    pub fn poll(&mut self) -> bool {
        let Some((req, rx, _)) = &self.running else { return false };
        let done = match rx.try_recv() { Ok(d) => d, Err(std::sync::mpsc::TryRecvError::Empty) => return false, Err(_) => Err(AiError::Cancelled) };
        let req = req.clone();
        self.running = None;
        self.phase = match done {
            Err(AiError::Cancelled) => Phase::Idle,
            Err(e) => Phase::Failed(e.to_string()),
            Ok(c) => match parse(&req, &c.local_text) { Ok(p) => Phase::Proposal(p), Err(e) => Phase::Failed(e.to_string()) },
        };
        true
    }
    /// The caller takes the proposal (to show it / fill a field). The flow never applies anything itself.
    pub fn take_proposal(&mut self) -> Option<Proposal> {
        match std::mem::replace(&mut self.phase, Phase::Idle) { Phase::Proposal(p) => Some(p), other => { self.phase = other; None } }
    }
    pub fn discard(&mut self) { self.cancel(); self.pending = None; if self.running.is_none() { self.phase = Phase::Idle } }
}

fn parse(req: &Request, text: &str) -> quoin_ai::Result<Proposal> {
    match req {
        Request::Regex { must_match, must_not_match } => parse_regex_proposal(text, must_match, must_not_match).map(Proposal::Regex),
        Request::Describe { columns } => { let c: Vec<&str> = columns.iter().map(|s| s.as_str()).collect(); parse_description(text, &c).map(Proposal::Describe) }
    }
}
