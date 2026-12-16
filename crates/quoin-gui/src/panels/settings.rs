//! Settings (design/files.md section 8): theme, Vim keys, the AI and agent-control switches (off by default) and the key bindings table
//! with capture and conflicts. Strictness is not a setting here (it stays STRICT by default). The app writes the config on Apply.
use crate::keymap::{Action, Config, Context, KeyEv, Theme, DEFAULT_KEYS};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureResult { Bound, Cleared, Cancelled, Conflict { with: Action, key: String }, /// The key is bound to another action in a related context (an ancestor or a descendant): both can stay, the more specific one wins.
    Shadow { with: Action, key: String, context: Context }, Refused(String) }

#[derive(Clone, Debug)]
pub struct BindingRow { pub action: Action, pub keys: Vec<String>, pub modified: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending { pub action: Action, pub spec: String, pub with: Action, /// The related context that holds the other binding (`None`: the clash is inside the selected context).
    pub other: Option<Context> }

pub struct SettingsState { cfg: Config, capture: Option<Action>, pending: Option<Pending>, ctx: Context }

/// "mod+alt+k" -> the canonical form the resolver uses.
fn canon_spec(spec: &str) -> String {
    let parts: Vec<&str> = spec.split('+').collect();
    let (key, mods) = parts.split_last().map(|(k, m)| (*k, m.join("+"))).unwrap_or(("", String::new()));
    KeyEv::new(key, &mods).canon()
}
fn needs_modifier(key: &str) -> bool { key.chars().count() == 1 && key.chars().all(|c| c.is_alphanumeric() || c.is_ascii_punctuation()) }

impl SettingsState {
    pub fn new(cfg: Config) -> SettingsState { SettingsState { cfg, capture: None, pending: None, ctx: Context::Global } }
    pub fn config(&self) -> &Config { &self.cfg }
    /// The context the table shows and capture binds in.
    pub fn context(&self) -> Context { self.ctx }
    pub fn set_context(&mut self, c: Context) { self.ctx = c; self.capture = None; self.pending = None }
    pub fn set_theme(&mut self, t: Theme) { self.cfg.theme = t }
    pub fn set_lang(&mut self, l: quoin_core::lang::Lang) { self.cfg.lang = l }
    pub fn set_ai(&mut self, on: bool) { self.cfg.ai = on }
    pub fn set_control(&mut self, on: bool) { self.cfg.control = on }

    /// canonical key -> action as the resolver would see it (defaults, then the user's overrides; `none` masks a default).
    fn effective(&self) -> BTreeMap<String, Action> {
        let mut m = BTreeMap::new();
        for (k, a) in DEFAULT_KEYS { m.insert(canon_spec(k), Action::from_name(a).unwrap_or(Action::None)); }
        for (k, a) in &self.cfg.keys {
            let act = Action::from_name(a).unwrap_or(Action::None);
            if act == Action::None { m.remove(&canon_spec(k)); } else { m.insert(canon_spec(k), act); }
        }
        m
    }
    /// What is bound in exactly one context (`Global` includes the defaults).
    fn effective_in(&self, c: Context) -> BTreeMap<String, Action> {
        if c == Context::Global { return self.effective() }
        self.cfg.contexts.get(&c).into_iter().flatten().filter_map(|(k, a)| Action::from_name(a).filter(|x| *x != Action::None).map(|x| (canon_spec(k), x))).collect()
    }
    pub fn keys_of(&self, a: Action) -> Vec<String> { self.effective().into_iter().filter(|(_, x)| *x == a).map(|(k, _)| k).collect() }
    /// The table (search box = `filter`, matched on the action name, label or key).
    pub fn rows(&self, filter: &str) -> Vec<BindingRow> {
        let f = filter.to_lowercase();
        let eff = self.effective_in(self.ctx);
        let own = self.cfg.context_keys(self.ctx);
        let overridden: Vec<Action> = own.values().filter_map(|a| Action::from_name(a)).collect();
        let masked: Vec<String> = if self.ctx == Context::Global { own.iter().filter(|(_, a)| Action::from_name(a) == Some(Action::None)).map(|(k, _)| canon_spec(k)).collect() } else { vec![] };
        Action::ALL.iter().copied().filter(|a| *a != Action::None).filter_map(|action| {
            let keys: Vec<String> = eff.iter().filter(|(_, x)| **x == action).map(|(k, _)| k.clone()).collect();
            let modified = overridden.contains(&action) || self.ctx == Context::Global && DEFAULT_KEYS.iter().any(|(k, a)| Action::from_name(a) == Some(action) && masked.contains(&canon_spec(k)));
            let hit = f.is_empty() || action.name().contains(&f) || action.label().to_lowercase().contains(&f) || keys.iter().any(|k| k.contains(&f));
            hit.then_some(BindingRow { action, keys, modified })
        }).collect()
    }

    pub fn begin_capture(&mut self, a: Action) { self.capture = Some(a); self.pending = None }
    pub fn capturing(&self) -> Option<Action> { self.capture }
    pub fn pending_conflict(&self) -> Option<&Pending> { self.pending.as_ref() }
    /// The next key pressed while capturing. Esc cancels, Backspace clears the action's keys, a clash opens a conflict (nothing written).
    pub fn capture_key(&mut self, ev: &KeyEv) -> CaptureResult {
        let Some(action) = self.capture else { return CaptureResult::Cancelled };
        if ev.key == "escape" && ev.canon() == "escape" { self.capture = None; return CaptureResult::Cancelled }
        if ev.key == "backspace" && ev.canon() == "backspace" { self.clear_binding(action); self.capture = None; return CaptureResult::Cleared }
        if needs_modifier(&ev.key) && !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt) { return CaptureResult::Refused("a key needs Mod, Ctrl or Alt: plain typing stays free".into()) }
        let spec = ev.canon();
        if let Some(&with) = self.effective_in(self.ctx).get(&spec) {
            if with == action { self.capture = None; return CaptureResult::Bound }
            self.pending = Some(Pending { action, spec: spec.clone(), with, other: None });
            self.capture = None;
            return CaptureResult::Conflict { with, key: spec };
        }
        // a related context (ancestor: shadowed by the new binding; descendant: shadows it) holds the key for another action
        for c in Context::ALL {
            if c == self.ctx || !(self.ctx.chain().contains(&c) || c.chain().contains(&self.ctx)) { continue }
            if let Some(&with) = self.effective_in(c).get(&spec) && with != action {
                self.pending = Some(Pending { action, spec: spec.clone(), with, other: Some(c) });
                self.capture = None;
                return CaptureResult::Shadow { with, key: spec, context: c };
            }
        }
        self.bind(action, &spec);
        self.capture = None;
        CaptureResult::Bound
    }
    fn bind(&mut self, a: Action, spec: &str) {
        if self.ctx == Context::Global { self.cfg.keys.insert(spec.to_string(), a.name().to_string()); }
        else { self.cfg.contexts.entry(self.ctx).or_default().insert(spec.to_string(), a.name().to_string()); }
    }
    /// Remove the binding of `spec` in context `c` (a global default is masked with `none`).
    fn unbind(&mut self, c: Context, spec: &str) {
        if c == Context::Global { self.cfg.keys.retain(|k, _| canon_spec(k) != spec); self.cfg.keys.insert(spec.to_string(), "none".into()); }
        else if let Some(m) = self.cfg.contexts.get_mut(&c) { m.retain(|k, _| canon_spec(k) != spec); if m.is_empty() { self.cfg.contexts.remove(&c); } }
    }
    /// Replace = the key moves to the new action (the other binding, in this context or the related one, is removed); otherwise nothing changes.
    pub fn resolve_conflict(&mut self, replace: bool) {
        if let Some(p) = self.pending.take() && replace {
            if let Some(c) = p.other { self.unbind(c, &p.spec) }
            self.bind(p.action, &p.spec)
        }
    }
    /// "Garder les deux": only when the other binding lives in a different context (the more specific one wins); inside one context a key has one action.
    pub fn keep_both(&mut self) {
        if self.pending.as_ref().is_some_and(|p| p.other.is_some()) { let p = self.pending.take().unwrap(); self.bind(p.action, &p.spec) }
    }
    /// Remove every key of the action (a default key is masked with `none`, so the file says it was removed on purpose).
    pub fn clear_binding(&mut self, a: Action) {
        if self.ctx != Context::Global { self.drop_own(a); return }
        self.cfg.keys.retain(|_, x| Action::from_name(x) != Some(a));
        for (k, act) in DEFAULT_KEYS { if Action::from_name(act) == Some(a) { self.cfg.keys.insert(canon_spec(k), "none".into()); } }
    }
    /// Remove the selected (non-global) context's bindings of an action.
    fn drop_own(&mut self, a: Action) {
        if let Some(m) = self.cfg.contexts.get_mut(&self.ctx) { m.retain(|_, x| Action::from_name(x) != Some(a)); if m.is_empty() { self.cfg.contexts.remove(&self.ctx); } }
    }
    pub fn reset_binding(&mut self, a: Action) {
        if self.ctx != Context::Global { self.drop_own(a); return }
        let defaults: Vec<String> = DEFAULT_KEYS.iter().filter(|(_, x)| Action::from_name(x) == Some(a)).map(|(k, _)| canon_spec(k)).collect();
        self.cfg.keys.retain(|k, x| Action::from_name(x) != Some(a) && !(defaults.contains(&canon_spec(k)) && x == "none"));
        // a default key another action took over comes back to this one
        for d in &defaults { self.cfg.keys.remove(d); }
    }
    pub fn reset_all_bindings(&mut self) { self.cfg.keys.clear(); self.cfg.contexts.clear(); self.capture = None; self.pending = None }

    pub fn toml_text(&self) -> String { self.cfg.to_toml() }
    /// Apply the text of the TOML view; an invalid text is an error with its line and the previous config is kept.
    pub fn apply_toml(&mut self, text: &str) -> Result<(), String> {
        let c = Config::from_toml(text)?;
        self.cfg = c;
        Ok(())
    }
}

// ---------- the panel ----------
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};

fn key_name(k: egui::Key) -> String {
    use egui::Key;
    match k {
        Key::ArrowUp => "up".into(), Key::ArrowDown => "down".into(), Key::ArrowLeft => "left".into(), Key::ArrowRight => "right".into(),
        Key::Slash => "slash".into(), Key::Minus => "minus".into(), Key::Equals | Key::Plus => "equals".into(),
        Key::Num0 => "0".into(), Key::Num1 => "1".into(), Key::Num2 => "2".into(), Key::Num3 => "3".into(), Key::Num4 => "4".into(),
        Key::Num5 => "5".into(), Key::Num6 => "6".into(), Key::Num7 => "7".into(), Key::Num8 => "8".into(), Key::Num9 => "9".into(),
        k => format!("{k:?}").to_lowercase(),
    }
}

pub struct SettingsPanel { st: SettingsState, applied: Config, filter: String, toml_mode: bool, toml: String, msg: Option<(bool, String)> }
impl SettingsPanel {
    pub fn new(cfg: Config) -> SettingsPanel { SettingsPanel { st: SettingsState::new(cfg.clone()), applied: cfg, filter: String::new(), toml_mode: false, toml: String::new(), msg: None } }
    pub fn state(&self) -> &SettingsState { &self.st }
    pub fn state_mut(&mut self) -> &mut SettingsState { &mut self.st }
    /// The config the owner applied and the app has not yet taken.
    pub fn dirty(&self) -> bool { self.st.config().to_toml() != self.applied.to_toml() }
}
impl Panel for SettingsPanel {
    fn id(&self) -> &'static str { "settings" }
    fn title(&self) -> String { tp("settings.title").to_string() }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, _doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let mut ev = vec![];
        // key capture first: the next key press goes to the table, not to the app
        if let Some(a) = self.st.capturing() {
            let evs = ui.input(|i| i.events.clone());
            for e in evs {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                    let k = KeyEv { key: key_name(key), mods: crate::keymap::Mods { cmd: modifiers.command, ctrl: modifiers.ctrl && cfg!(target_os = "macos"), alt: modifiers.alt, shift: modifiers.shift } };
                    match self.st.capture_key(&k) {
                        CaptureResult::Refused(m) => { self.msg = Some((false, m)); self.st.begin_capture(a) }
                        CaptureResult::Conflict { .. } | CaptureResult::Shadow { .. } => self.msg = None,
                        _ => self.msg = None,
                    }
                    break;
                }
            }
            // the capture owns the keyboard: nothing it saw goes on to the grid or the shortcuts of the app
            ui.ctx().input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { .. })));
            ui.ctx().request_repaint();
        }
        // the key table is the one scroll area: it takes the height left between the headings and the bottom bar (buttons always in view)
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut cfg = self.st.config().clone();
        egui::CollapsingHeader::new(tp("settings.general")).id_salt("settings_general").default_open(false).show(ui, |ui| {
        ui.heading(tp("settings.appearance"));
        ui.horizontal(|ui| { ui.selectable_value(&mut cfg.theme, Theme::Dark, tp("settings.dark")); ui.selectable_value(&mut cfg.theme, Theme::Light, tp("settings.light")); });
        ui.horizontal(|ui| { ui.label(tp("settings.language")); ui.selectable_value(&mut cfg.lang, quoin_core::lang::Lang::En, tp("settings.language.en")); ui.selectable_value(&mut cfg.lang, quoin_core::lang::Lang::Fr, tp("settings.language.fr")); });
        ui.separator();
        ui.heading(tp("settings.optional"));
        crate::theme::check(ui, &mut cfg.ai, tp("settings.ai"));
        ui.label(RichText::new(tp("settings.ai.note")).small().color(p.dim));
        crate::theme::check(ui, &mut cfg.control, tp("settings.control"));
        ui.label(RichText::new(tp("settings.control.note")).small().color(p.dim));
        });
        self.st.set_theme(cfg.theme); self.st.set_lang(cfg.lang); self.st.set_ai(cfg.ai); self.st.set_control(cfg.control);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(tp("settings.context"));
            let mut c = self.st.context();
            for x in Context::ALL { ui.selectable_value(&mut c, x, x.label()); }
            if c != self.st.context() { self.st.set_context(c); self.msg = None }
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tp("settings.search")).desired_width(150.0)); if ui.button(tp("settings.reset_all")).clicked() { self.st.reset_all_bindings() }
        });
        if let Some(c) = self.st.pending_conflict().cloned() {
            ui.horizontal_wrapped(|ui| {
                let text = match c.other {
                    Some(o) => tf("settings.shadow", &[("key", c.spec.clone()), ("with", c.with.label().to_string()), ("ctx", o.label().to_string())]),
                    None => tf("settings.conflict", &[("key", c.spec.clone()), ("with", c.with.label().to_string())]),
                };
                ui.colored_label(p.warn, format!("! {text}"));
                if ui.button(tp("settings.replace")).clicked() { self.st.resolve_conflict(true) }
                if c.other.is_some() && ui.button(tp("settings.keep_both")).clicked() { self.st.keep_both() }
                if ui.button(tp("settings.keep")).clicked() { self.st.resolve_conflict(false) }
            });
        }
        if let Some((ok, m)) = &self.msg { ui.colored_label(if *ok { p.ok } else { p.error }, m); }
        let rows = self.st.rows(&self.filter);
        let mut act: Option<(Action, u8)> = None;
        let keys_h = (ui.available_height() - if self.toml_mode { 150.0 } else { 0.0 } - 40.0).max(96.0);
        egui::ScrollArea::vertical().max_height(keys_h).auto_shrink([false, false]).id_salt("keys").show_rows(ui, 24.0, rows.len(), |ui, range| {
            for r in &rows[range] {
                ui.horizontal(|ui| {
                    ui.add_sized([200.0, 20.0], egui::Label::new(RichText::new(r.action.label()).color(if r.modified { p.accent } else { p.text })).truncate());
                    let capturing = self.st.capturing() == Some(r.action);
                    let txt = if capturing { tp("settings.press").to_string() } else if r.keys.is_empty() { "—".into() } else { r.keys.join("  ") };
                    if ui.add(egui::Button::new(RichText::new(txt).monospace()).min_size(egui::vec2(160.0, 20.0))).clicked() { act = Some((r.action, 0)) }
                    if r.modified && ui.small_button(tp("settings.reset")).clicked() { act = Some((r.action, 1)) }
                });
            }
        });
        match act { Some((a, 0)) => self.st.begin_capture(a), Some((a, _)) => self.st.reset_binding(a), None => {} }
        if self.toml_mode {
            if self.toml.is_empty() { self.toml = self.st.toml_text() }
            ui.add(egui::TextEdit::multiline(&mut self.toml).code_editor().desired_rows(6).desired_width(f32::INFINITY));
            if ui.button(tp("settings.toml.apply")).clicked() { match self.st.apply_toml(&self.toml) { Ok(()) => self.msg = Some((true, tp("settings.toml.ok").to_string())), Err(e) => self.msg = Some((false, e)) } }
        } else { self.toml.clear() }
        ui.separator();
        ui.horizontal(|ui| {
            crate::theme::check(ui, &mut self.toml_mode, tp("settings.toml"));
            if ui.add_enabled(self.dirty(), crate::theme::primary(tp("settings.apply"), p)).clicked() {
                self.applied = self.st.config().clone();
                ev.push(PanelEvent::ApplyConfig(self.applied.clone()));
                ev.push(PanelEvent::Status(tp("settings.applied").to_string()));
            }
            if ui.add_enabled(self.dirty(), egui::Button::new(tp("settings.cancel"))).clicked() {
                self.st = SettingsState::new(self.applied.clone()); self.toml.clear(); self.msg = None;
            }
        });
        ev
    }
}
