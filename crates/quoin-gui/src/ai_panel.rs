//! Docked AI panel (design/ai.md): consent, key, regex-from-description, describe-file; every send goes through the exact preview.
//! Only built with feature `ai` and only shown when the config says `ai = true`.
use crate::ai_flow::{AiBackend, AiFlow, ClientBackend, Phase, Proposal, Request};
use crate::model::Doc;
use crate::theme::Palette;
use quoin_ai::features::{describe_payload, regex_payload, TableContext};
use quoin_ai::payload::ColumnMeta;
use quoin_ai::redact::RedactionPolicy;
use quoin_ai::{AiClient, AiConfig, KeyStore, KeychainStore, ProviderKind, Secret, SentLog};
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use std::sync::Arc;

pub enum AiAction { /// Put this pattern in the filter bar (not applied).
    UseAsFilter(String),
    /// The user declined: close the panel.
    Close }

pub struct AiPanel {
    flow: AiFlow,
    provider: ProviderKind,
    consented: bool,
    has_key: bool,
    key_input: String,
    desc: String,
    must: String,
    must_not: String,
    note: String,
    last_describe: Option<String>,
}

fn dir() -> PathBuf { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/quoin") }
fn consent_path(p: ProviderKind) -> PathBuf { dir().join(format!("ai-consent-{}", p.as_str())) }

fn backend(enabled: bool, provider: ProviderKind) -> Result<Arc<dyn AiBackend>, String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let cfg = AiConfig { enabled, provider, ..AiConfig::default() };
    let client = AiClient::builder(cfg).sent_log(SentLog::open(dir().join("ai-sent.jsonl")).map_err(|e| e.to_string())?).build().map_err(|e| e.to_string())?;
    Ok(Arc::new(ClientBackend::new(client).map_err(|e| e.to_string())?))
}

/// Offline stand-in for screenshots and demos (`QUOIN_AI_FAKE=1`): answers a canned regex, sends nothing anywhere.
struct FakeBackend;
impl AiBackend for FakeBackend {
    fn availability(&self) -> Result<(), String> { Ok(()) }
    fn label(&self) -> String { crate::i18n::t("ai.fake").into() }
    fn estimate(&self, _: &quoin_ai::payload::Payload) -> crate::ai_flow::Estimate { crate::ai_flow::Estimate { input_tokens: 300, max_output_tokens: 100, usd_max: Some(0.0021) } }
    fn send(&self, _: quoin_ai::payload::ApprovedPayload, _: &tokio_util::sync::CancellationToken) -> Result<quoin_ai::provider::Completion, quoin_ai::AiError> {
        let t = r#"{"pattern":"^\\d{5}$","explanation":"cinq chiffres exactement"}"#.to_string();
        Ok(quoin_ai::provider::Completion { text: t.clone(), local_text: t, ..Default::default() })
    }
}

impl AiPanel {
    pub fn new() -> Result<AiPanel, String> {
        if std::env::var_os("QUOIN_AI_FAKE").is_some() {
            return Ok(AiPanel { flow: AiFlow::new(Arc::new(FakeBackend)), provider: ProviderKind::Anthropic, consented: true, has_key: true, key_input: String::new(), desc: "codes postaux français".into(), must: "75001".into(), must_not: "7500".into(), note: String::new(), last_describe: None });
        }
        let provider = ProviderKind::Anthropic;
        let consented = consent_path(provider).exists();
        Ok(AiPanel {
            flow: AiFlow::new(backend(consented, provider)?), provider, consented, has_key: KeychainStore.get(provider).ok().flatten().is_some(),
            key_input: String::new(), desc: String::new(), must: String::new(), must_not: String::new(), note: String::new(), last_describe: None,
        })
    }
    /// Scripted screenshots: do what the "Aperçu" button does.
    pub fn demo_preview(&mut self, doc: &Doc) {
        let (mm, mn) = (lines(&self.must), lines(&self.must_not));
        let p = regex_payload(&Self::context(doc), self.desc.trim(), &mm, &mn);
        let _ = self.flow.prepare(p, Request::Regex { must_match: mm, must_not_match: mn });
    }
    /// Scripted screenshots: press Send in the preview.
    pub fn demo_send(&mut self) { let _ = self.flow.send(); }
    fn context(doc: &Doc) -> TableContext {
        let n = doc.ncols();
        let columns = (0..n).map(|j| ColumnMeta::new(&doc.header(j), "text")).collect();
        let sample_rows = (0..doc.nrows().min(5)).map(|i| (0..n).map(|j| doc.cell_preview(i, j, 80)).collect()).collect();
        TableContext { table: "data".into(), columns, sample_rows, policy: RedactionPolicy::default() }
    }
    /// Panel content (hosted by the dock).
    pub fn body(&mut self, ui: &mut egui::Ui, pal: &Palette, doc: Option<&Doc>) -> Option<AiAction> {
        let ctx = &ui.ctx().clone();
        self.flow.poll();
        if matches!(self.flow.phase(), Phase::Sending) { ctx.request_repaint_after(std::time::Duration::from_millis(100)) }
        let mut action = None;
        (|ui: &mut egui::Ui| {
            ui.horizontal(|ui| { ui.label(RichText::new("IA").strong().color(pal.cursor)); ui.label(RichText::new(self.flow.label()).small().color(pal.dim)); });
            ui.separator();
            if !self.consented { self.ui_consent(ui, &mut action); return }
            if !self.has_key { self.ui_key(ui); return }
            self.ui_main(ui, pal, doc, &mut action);
        })(ui);
        action
    }
    fn ui_consent(&mut self, ui: &mut egui::Ui, action: &mut Option<AiAction>) {
        ui.heading(crate::i18n::t("ai.enable_q"));
        ui.label(crate::i18n::t("ai.c1"));
        ui.label(crate::i18n::t("ai.c2"));
        ui.label(crate::i18n::t("ai.c3"));
        ui.label(crate::i18n::t("ai.c4"));
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("ai.no")).clicked() { *action = Some(AiAction::Close) }
            if ui.button(crate::i18n::t("ai.yes")).clicked() {
                if std::fs::create_dir_all(dir()).is_ok() && std::fs::write(consent_path(self.provider), b"ok").is_ok() {
                    self.consented = true;
                    match backend(true, self.provider) { Ok(b) => self.flow = AiFlow::new(b), Err(e) => self.note = e }
                }
            }
        });
        if !self.note.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.note); }
    }
    fn ui_key(&mut self, ui: &mut egui::Ui) {
        ui.label(crate::i18n::t("ai.key_label"));
        ui.add(egui::TextEdit::singleline(&mut self.key_input).password(true).desired_width(300.0));
        if ui.add_enabled(!self.key_input.trim().is_empty(), egui::Button::new(crate::i18n::t("ai.key_save"))).clicked() {
            match KeychainStore.set(self.provider, Secret::new(self.key_input.trim())) { Ok(()) => { self.has_key = true; self.note.clear() } Err(e) => self.note = e.to_string() }
            self.key_input.clear();
        }
        if !self.note.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.note); }
    }
    fn ui_main(&mut self, ui: &mut egui::Ui, pal: &Palette, doc: Option<&Doc>, action: &mut Option<AiAction>) {
        let avail = self.flow.availability();
        if let Err(why) = &avail { ui.colored_label(pal.dim, crate::i18n::tf("ai.unavailable", &[("why", why.to_string())])); }
        // ---- state-dependent body
        match self.flow.phase() {
            Phase::Idle => {
                ui.label(crate::i18n::t("ai.regex_from"));
                ui.add(egui::TextEdit::multiline(&mut self.desc).desired_rows(2).desired_width(f32::INFINITY).hint_text(crate::i18n::t("ai.hint")));
                ui.label(RichText::new(crate::i18n::t("ai.must")).small());
                ui.add(egui::TextEdit::multiline(&mut self.must).desired_rows(2).desired_width(f32::INFINITY));
                ui.label(RichText::new(crate::i18n::t("ai.must_not")).small());
                ui.add(egui::TextEdit::multiline(&mut self.must_not).desired_rows(2).desired_width(f32::INFINITY));
                let can = avail.is_ok() && doc.is_some() && !self.desc.trim().is_empty();
                if ui.add_enabled(can, egui::Button::new(crate::i18n::t("ai.preview"))).clicked() {
                    let (mm, mn) = (lines(&self.must), lines(&self.must_not));
                    let p = regex_payload(&Self::context(doc.unwrap()), self.desc.trim(), &mm, &mn);
                    if let Err(e) = self.flow.prepare(p, Request::Regex { must_match: mm, must_not_match: mn }) { self.note = e }
                }
                ui.separator();
                if ui.add_enabled(avail.is_ok() && doc.is_some(), egui::Button::new(crate::i18n::t("ai.describe"))).clicked() {
                    let d = doc.unwrap();
                    let cols: Vec<String> = (0..d.ncols()).map(|j| d.header(j)).collect();
                    if let Err(e) = self.flow.prepare(describe_payload(&Self::context(d)), Request::Describe { columns: cols }) { self.note = e }
                }
                if let Some(t) = &self.last_describe { ui.separator(); ui.label(RichText::new(crate::i18n::t("ai.described")).small().color(pal.dim)); ui.label(t); }
            }
            Phase::Preview { text, bytes, summary, estimate, label } => {
                ui.label(RichText::new(crate::i18n::tf("ai.send_to", &[("label", label.to_string())])).strong());
                ui.label(crate::i18n::tf("ai.cost", &[("summary", summary.to_string()), ("bytes", bytes.to_string()), ("inp", estimate.input_tokens.to_string()), ("out", estimate.max_output_tokens.to_string()), ("usd", estimate.usd_max.map_or(String::new(), |u| format!("  ·  ≤{u:.4} USD")))]));
                ui.label(RichText::new(crate::i18n::t("ai.exact")).small());
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| { ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().small()).wrap()); });
                let mut send = false; let mut cancel = false;
                ui.horizontal(|ui| { if ui.button(crate::i18n::t("job.cancel")).clicked() { cancel = true } if ui.button(crate::i18n::t("ai.send")).clicked() { send = true } });
                if cancel { self.flow.discard() }
                if send { if let Err(e) = self.flow.send() { self.note = e } }
            }
            Phase::Sending => {
                ui.horizontal(|ui| { ui.spinner(); ui.label(crate::i18n::t("ai.waiting")); });
                if ui.button(crate::i18n::t("job.cancel")).clicked() { self.flow.cancel() }
            }
            Phase::Failed(m) => {
                ui.colored_label(egui::Color32::LIGHT_RED, m.as_str());
                if ui.button(crate::i18n::t("ai.close")).clicked() { self.flow.discard() }
            }
            Phase::Proposal(p) => {
                ui.label(RichText::new(crate::i18n::t("ai.proposal")).color(pal.cursor));
                let mut take = false; let mut use_filter: Option<String> = None;
                match p {
                    Proposal::Regex(r) => {
                        ui.label(RichText::new(&r.pattern).monospace());
                        ui.label(&r.explanation);
                        ui.horizontal(|ui| {
                            if ui.button(crate::i18n::t("ai.use_filter")).clicked() { use_filter = Some(r.pattern.clone()); take = true }
                            if ui.button(crate::i18n::t("ai.copy")).clicked() { ui.ctx().copy_text(r.pattern.clone()) }
                            if ui.button(crate::i18n::t("ai.ignore")).clicked() { take = true }
                        });
                    }
                    Proposal::Describe(d) => {
                        ui.label(&d.summary);
                        for c in &d.columns { ui.label(RichText::new(format!("{} : {}", c.name, c.description)).small()); }
                        if ui.button(crate::i18n::t("ai.close")).clicked() { take = true }
                    }
                }
                if take {
                    if let Some(Proposal::Describe(d)) = self.flow.take_proposal() {
                        self.last_describe = Some(format!("{}\n{}", d.summary, d.columns.iter().map(|c| format!("{} : {}", c.name, c.description)).collect::<Vec<_>>().join("\n")));
                    }
                    if let Some(p) = use_filter { *action = Some(AiAction::UseAsFilter(p)) }
                }
            }
        }
        if !self.note.is_empty() { ui.colored_label(egui::Color32::LIGHT_RED, &self.note); }
    }
}
fn lines(s: &str) -> Vec<String> { s.lines().map(|l| l.to_string()).filter(|l| !l.is_empty()).collect() }
