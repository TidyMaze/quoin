use crate::grid::{self, GridOut, ROW_H};
use crate::keymap::{Action, Config, KeyEv, Mods, Resolver, Theme};
use crate::i18n::{t, tf, tn};
use crate::model::*;
use crate::theme::Palette;
use quoin_core::{Allow, Eol, Encoding, OpenError, OpenOptions, Repair, SortKind};
use eframe::egui::{self, Align2, Color32, Key, RichText};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

type Opened = (PathBuf, OpenOptions, Result<Doc, GuiError>, f64);
struct Loading { path: PathBuf }

enum Dialog {
    Delimiter { path: PathBuf, opts: OpenOptions, text: String },
    ConfirmClose(usize),
    ConfirmQuit,
    Conflict(usize),
    Help,
    #[cfg(feature = "control")]
    AgentOpen(PathBuf),
    #[cfg(feature = "control")]
    AgentSettings(String),
    Message(String),
    Repair(String),
    SaveRefused(usize),
}
#[derive(PartialEq, Clone, Copy)]
enum Bar { Find, Filter }

pub struct Timing { pub t0: Instant, on: bool, frames: Vec<f64>, wall: Vec<f64>, last: Option<Instant>, first_done: bool, first_grid: bool, grid_frames: Vec<f64>, cells: usize, exit_after: Option<f64> }
impl Timing {
    pub fn new(t0: Instant) -> Timing {
        Timing { t0, on: std::env::var("QUOIN_TIMING").is_ok_and(|v| v != "0"), frames: vec![], wall: vec![], last: None, first_done: false, first_grid: false, grid_frames: vec![], cells: 0,
            exit_after: std::env::var("QUOIN_EXIT_AFTER").ok().and_then(|s| s.parse().ok()) }
    }
    fn log(&self, s: &str) { if self.on { eprintln!("[timing] {:>8.1} ms  {s}", self.t0.elapsed().as_secs_f64() * 1000.0) } }
    pub fn report(&self) {
        if !self.on || self.grid_frames.len() < 3 { return }
        let q = |v: &[f64], f: f64| { let mut s = v.to_vec(); s.sort_by(|a, b| a.partial_cmp(b).unwrap()); s[((s.len() as f64 - 1.0) * f) as usize] };
        eprintln!("[timing] grid frames={} cells/frame~{} cpu_ms p50={:.2} p95={:.2} p99={:.2} max={:.2} | wall_ms p50={:.2} p95={:.2} p99={:.2}",
            self.grid_frames.len(), self.cells, q(&self.grid_frames, 0.5), q(&self.grid_frames, 0.95), q(&self.grid_frames, 0.99), q(&self.grid_frames, 1.0),
            q(&self.wall, 0.5), q(&self.wall, 0.95), q(&self.wall, 0.99));
    }
}

static SHOT_SLOT: std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>> = std::sync::Mutex::new(None);

use crate::dock::{Dock, DockTab};
use egui_phosphor::regular as ph;

struct AppViewer<'a> { app: &'a mut App, out: GridOut }
impl egui_dock::TabViewer for AppViewer<'_> {
    type Tab = DockTab;
    fn id(&mut self, tab: &mut DockTab) -> egui::Id { egui::Id::new(("quoin_dock", format!("{tab:?}"))) }
    fn title(&mut self, tab: &mut DockTab) -> egui::WidgetText {
        // redesign B+C: Problems carries its count as a badge (error colour on error_bg, the number is the word)
        if *tab == DockTab::Errors {
            let (pal, n) = (self.app.pal, self.app.ws.docs.get(self.app.ws.active).map_or(0, |d| d.error_count()));
            let mut job = egui::text::LayoutJob::default();
            job.append(t("tab.problems"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: egui::Color32::PLACEHOLDER, ..Default::default() }); // the tab style colours the word
            job.append(&format!(" {} ", fmt_n(n)), 6.0, egui::TextFormat { font_id: egui::FontId::proportional(11.5), color: pal.error, background: pal.error_bg, ..Default::default() });
            return job.into();
        }
        self.app.dock_title(*tab).into()
    }
    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut DockTab) { let mut out = std::mem::take(&mut self.out); self.app.dock_tab_ui(ui, *tab, &mut out); self.out = out }
    fn is_closeable(&self, tab: &DockTab) -> bool { *tab != DockTab::Grid }
    fn scroll_bars(&self, _tab: &DockTab) -> [bool; 2] { [false, false] }
}

pub struct App {
    dock: Dock,
    registry: crate::panels::Registry,
    #[cfg(feature = "control")]
    control: Option<crate::control_host::ControlHost>, // attached mode; only when the config says `control = true`
    #[cfg(feature = "sql")]
    sql_script: Option<(String, bool)>,
    /// Script hook `focus:`: report the window as focused (screenshots of text editors: egui hides the caret and the completion popup in an unfocused window).
    force_focus: bool,
    /// Focus came from the keyboard (Tab) since the last pointer press: draw the focus ring (like CSS :focus-visible).
    focus_visible: bool,
    #[cfg(feature = "sql")]
    sql: (Option<crate::sql_panel::SqlPanel>, bool), // (panel built on first open, open)
    #[cfg(feature = "ai")]
    ai: Option<(crate::ai_panel::AiPanel, bool)>, // (panel, open): only built when the config says `ai = true`
    ws: Workspace,
    res: Resolver,
    pal: Palette,
    theme: Theme,
    open_rx: Receiver<Opened>,
    open_tx: Sender<Opened>,
    loading: Vec<Loading>,
    dialog: Option<Dialog>,
    bar: Option<(Bar, bool)>, // (kind, focus pending)
    bar_text: String,
    bar_col_scope: bool,
    errors_open: bool,
    char_w: f32,
    page_rows: usize,
    watcher: Option<notify::RecommendedWatcher>,
    watched: HashSet<PathBuf>,
    watch_rx: Receiver<PathBuf>,
    watch_tx: Sender<PathBuf>,
    last_title: String,
    last_disk_check: Instant,
    timing: Timing,
    cfg_error: Option<String>,
    quit_ok: bool,
    drag_tab: Option<usize>,
    cancel_job: bool,
    shot: Option<(String, bool)>,
    shot_since: Option<std::time::Instant>,
    script: std::collections::VecDeque<String>,
    script_wait: u32,
    script_shots: Vec<String>,
    /// Side bar: (open file, its folder's CSV/TSV files, read at): re-read every 3 s or when the open file changes.
    side_files: Option<(PathBuf, Vec<PathBuf>, Instant)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>, cfg: Config, cfg_error: Option<String>, t0: Instant) -> App {
        let (open_tx, open_rx) = channel();
        let (watch_tx, watch_rx) = channel();
        let theme = cfg.theme;
        quoin_core::lang::set_lang(cfg.lang);
        cc.egui_ctx.set_theme(if theme == Theme::Dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
        cc.egui_ctx.set_visuals_of(if theme == Theme::Dark { egui::Theme::Dark } else { egui::Theme::Light }, Palette::visuals(theme));
        if std::env::var("QUOIN_NOFONTS").is_err() { install_fonts(&cc.egui_ctx); }
        let mut style = (*cc.egui_ctx.global_style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.menu_margin = egui::Margin::same(4);
        crate::theme::set_text_styles(&mut style);
        cc.egui_ctx.set_global_style(style);
        let ctx = cc.egui_ctx.clone();
        let wtx = watch_tx.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res { for p in ev.paths { let _ = wtx.send(p); } ctx.request_repaint(); }
        }).ok();
        #[cfg(feature = "ai")]
        let ai = if cfg.ai { crate::ai_panel::AiPanel::new().ok().map(|p| (p, false)) } else { None };
        #[cfg(feature = "control")]
        let control = if cfg.control { crate::control_host::ControlHost::start().map_err(|e| eprintln!("quoin: control socket: {e}")).ok() } else { None };
        let mut app = App {
            #[cfg(feature = "control")]
            control,
            #[cfg(feature = "ai")]
            ai,
            #[cfg(feature = "sql")]
            sql_script: None,
            force_focus: false, focus_visible: false, side_files: None,
            #[cfg(feature = "sql")]
            sql: (None, false),
            dock: Dock::new(), registry: crate::panels::Registry::default(), ws: Workspace::default(), res: Resolver::new(cfg), pal: Palette::of(theme), theme, open_rx, open_tx, loading: vec![], dialog: None, bar: None, bar_text: String::new(),
            bar_col_scope: false, errors_open: true, char_w: 7.8, page_rows: 30, watcher, watched: HashSet::new(), watch_rx, watch_tx,
            last_title: String::new(), last_disk_check: Instant::now(), timing: Timing::new(t0), cfg_error, quit_ok: false, drag_tab: None, cancel_job: false,
            script: crate::script_shot::parse(&std::env::var("QUOIN_SCRIPT").unwrap_or_default()), script_wait: 0, script_shots: vec![],
            shot: std::env::var("QUOIN_SHOT").ok().map(|p| (p, false)), shot_since: None,
        };
        app.timing.log("App::new (window + gpu ready)");
        {
            use crate::panels::{diff::DiffPanel, export::ExportPanel, groupby::GroupByPanel, replace::ReplacePanel, settings::SettingsPanel, stats::StatsPanel, typing::TypesPanel};
            let c = app.res.config().clone();
            app.register_panel(Box::new(ReplacePanel::new())); app.register_panel(Box::new(TypesPanel::new())); app.register_panel(Box::new(StatsPanel::new()));
            app.register_panel(Box::new(GroupByPanel::new())); app.register_panel(Box::new(DiffPanel::new())); app.register_panel(Box::new(ExportPanel::new()));
            app.register_panel(Box::new(SettingsPanel::new(c)));
        }
        for f in files { app.start_open(&cc.egui_ctx, f, OpenOptions::default()) }
        app
    }

    /// Headless runs (T41): the QUOIN_SCRIPT steps, given directly instead of through the environment.
    pub fn set_script(&mut self, script: &str) { self.script = crate::script_shot::parse(script); self.script_wait = 0 }
    /// The script has no step left and no screenshot is pending.
    pub fn script_idle(&self) -> bool { self.script.is_empty() && self.shot.is_none() }
    /// Script steps that were not understood (unknown key names).
    pub fn script_errors(&self) -> &[String] { &self.script_shots }

    fn start_open(&mut self, ctx: &egui::Context, path: PathBuf, opts: OpenOptions) {
        if let Some(i) = self.ws.docs.iter().position(|d| d.path() == Some(path.as_path())) { if opts.allow == Allow::default() { self.ws.active = i; return } }
        self.loading.push(Loading { path: path.clone() });
        let (tx, ctx) = (self.open_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = Doc::open_lazy(&path, &opts);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let _ = tx.send((path, opts, r, ms));
            ctx.request_repaint();
        });
    }

    fn poll_open(&mut self, ctx: &egui::Context) {
        while let Ok((path, opts, r, ms)) = self.open_rx.try_recv() {
            self.loading.retain(|l| l.path != path);
            match r {
                Ok(mut d) => {
                    self.timing.log(&format!("table ready {} (open took {ms:.1} ms, {} rows x {} cols, {})", path.display(), d.nrows(), d.ncols(), d.mode_label()));
                    if d.error_count() > 0 { self.errors_open = true }
                    // same path reopened in lenient mode replaces the old tab
                    if let Some(i) = self.ws.docs.iter().position(|x| x.path() == Some(path.as_path())) { self.ws.docs.remove(i); }
                    self.ws.add(d);
                }
                Err(GuiError::Open(OpenError::DelimiterUnconfirmed { proposed })) => {
                    self.dialog = Some(Dialog::Delimiter { path, opts, text: (proposed as char).to_string() });
                }
                Err(e) => self.dialog = Some(Dialog::Message(format!("{}: {e}", path.display()))),
            }
            let _ = ctx;
        }
    }

    fn sync_watch(&mut self) {
        let Some(w) = self.watcher.as_mut() else { return };
        for d in &self.ws.docs {
            if let Some(p) = d.path() { if self.watched.insert(p.to_path_buf()) { use notify::Watcher; let _ = w.watch(p, notify::RecursiveMode::NonRecursive); } }
        }
    }

    fn check_disk(&mut self) {
        let mut touched = false;
        while self.watch_rx.try_recv().is_ok() { touched = true }
        if !touched && self.last_disk_check.elapsed() < Duration::from_secs(2) { return }
        self.last_disk_check = Instant::now();
        if self.dialog.is_some() { return }
        for i in 0..self.ws.docs.len() {
            match self.ws.docs[i].check_disk() {
                DiskState::Changed => {
                    if self.ws.docs[i].is_dirty() { self.dialog = Some(Dialog::Conflict(i)); return }
                    let _ = self.ws.docs[i].reload();
                    self.ws.docs[i].set_status(t("st.reloaded"));
                }
                DiskState::Missing => { if self.ws.docs[i].status() != t("st.missing") { self.ws.docs[i].set_status(t("st.missing")) } }
                DiskState::Same => {}
            }
        }
    }

    fn key_ev(key: Key, m: egui::Modifiers) -> KeyEv {
        let name = match key {
            Key::ArrowUp => "up".into(), Key::ArrowDown => "down".into(), Key::ArrowLeft => "left".into(), Key::ArrowRight => "right".into(),
            Key::Slash => "slash".into(), Key::Minus => "minus".into(), Key::Equals | Key::Plus => "equals".into(),
            Key::Num0 => "0".into(), Key::Num1 => "1".into(), Key::Num2 => "2".into(), Key::Num3 => "3".into(), Key::Num4 => "4".into(),
            Key::Num5 => "5".into(), Key::Num6 => "6".into(), Key::Num7 => "7".into(), Key::Num8 => "8".into(), Key::Num9 => "9".into(),
            k => format!("{k:?}").to_lowercase(),
        };
        KeyEv { key: name, mods: Mods { cmd: m.command, ctrl: m.ctrl && cfg!(target_os = "macos"), alt: m.alt, shift: m.shift } }
    }

    /// Where a key press lands (ADR 0026): a dialog, the cell editor, the SQL editor, a panel, else the grid.
    fn key_context(&mut self, ctx: &egui::Context) -> crate::keymap::Context {
        use crate::keymap::Context as C;
        if self.dialog.is_some() { return C::Dialog }
        if self.ws.cur().is_some_and(|d| d.is_editing()) { return C::CellEditor }
        let focused = self.dock.focused_tab();
        if ctx.egui_wants_keyboard_input() { return if matches!(focused, Some(DockTab::Sql)) { C::SqlEditor } else { C::Panel } }
        match focused { Some(DockTab::Panel(_)) | Some(DockTab::Errors) | Some(DockTab::Ai) => C::Panel, Some(DockTab::Sql) => C::SqlEditor, _ => C::Grid }
    }

    /// `busy`: a text widget or a dialog has the keyboard. Then only key events run, and only through the bindings set for that context (`resolve_specific`).
    fn handle_input(&mut self, ctx: &egui::Context, busy: bool) {
        let kctx = self.key_context(ctx);
        let events = ctx.input(|i| i.events.clone());
        let mut skip_text = false;
        for ev in events {
            match ev {
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    let k = Self::key_ev(key, modifiers);
                    if std::env::var("QUOIN_KEYLOG").is_ok() { eprintln!("keylog ctx={} busy={busy} key={} -> {:?}", kctx.name(), k.canon(), if busy { self.res.resolve_specific(&k, kctx) } else { self.res.resolve_in(&k, kctx) }) }
                    let a = if busy { self.res.resolve_specific(&k, kctx) } else { self.res.resolve_in(&k, kctx) };
                    if let Some(a) = a { skip_text = true; self.act(ctx, a) }
                }
                _ if busy => {}
                egui::Event::Copy => self.act(ctx, Action::Copy),
                egui::Event::Cut => self.act(ctx, Action::Cut),
                egui::Event::Paste(s) => { if let Some(d) = self.ws.cur() { if let Err(e) = d.paste(&s) { d.set_status(e.text()) } d.reveal = true } }
                egui::Event::Text(s) if !skip_text && !s.chars().all(|c| c.is_control()) => {
                    if let Some(d) = self.ws.cur() { if !d.is_editing() { if let Err(e) = d.begin_edit(Some(s)) { d.set_status(e.text()) } } }
                }
                egui::Event::Text(_) => skip_text = false,
                _ => {}
            }
        }
    }

    fn guess_kind(d: &Doc, j: usize) -> SortKind {
        let n = d.nrows().min(60);
        if n == 0 { return SortKind::Text }
        let num = (0..n).filter(|&i| { let v = d.value(i, j); v.trim().is_empty() || v.trim().parse::<f64>().is_ok() }).count();
        if num * 10 >= n * 9 { SortKind::Numeric } else { SortKind::Natural }
    }

    fn pick_open(&mut self, ctx: &egui::Context) {
        if let Some(files) = rfd::FileDialog::new().add_filter("tables", &["csv", "tsv", "tab", "txt"]).add_filter("all", &["*"]).pick_files() {
            for f in files { self.start_open(ctx, f, OpenOptions::default()) }
        }
    }
    fn save_as_dialog(&mut self) {
        let Some(d) = self.ws.cur() else { return };
        let mut dlg = rfd::FileDialog::new();
        if let Some(n) = d.path().and_then(|p| p.file_name()) { dlg = dlg.set_file_name(n.to_string_lossy().to_string()) }
        if let Some(p) = dlg.save_file() { if let Err(e) = d.start_save(Some(p)) { d.set_status(e.text()) } }
    }
    fn save_active(&mut self) {
        let Some(d) = self.ws.cur() else { return };
        if d.error_count() > 0 { let n = d.error_count(); self.dialog = Some(Dialog::SaveRefused(n)); return }
        match d.start_save(None) { Ok(()) => {}, Err(GuiError::NeedPath) => self.save_as_dialog(), Err(e) => d.set_status(e.text()) }
    }

    fn apply_theme(&mut self, ctx: &egui::Context, th: Theme) {
        self.theme = th; self.pal = Palette::of(th);
        ctx.set_theme(if th == Theme::Dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
        ctx.set_visuals_of(if th == Theme::Dark { egui::Theme::Dark } else { egui::Theme::Light }, Palette::visuals(th));
    }
    #[cfg(feature = "control")]
    fn settings_page(&self) -> quoin_control::protocol::SettingsPage {
        let c = self.res.config();
        quoin_control::protocol::SettingsPage { theme: if self.theme == Theme::Light { "light" } else { "dark" }.into(), lang: c.lang.code().into(), keys: c.keys.clone(), actions: crate::keymap::Action::ALL.iter().map(|a| a.name().to_string()).collect() }
    }
    /// The user allowed an agent's `set_settings`: validate everything first, then apply and write the config file.
    #[cfg(feature = "control")]
    fn apply_settings(&mut self, ctx: &egui::Context, req: crate::control_host::SettingsReq) -> Result<(), String> {
        let crate::control_host::SettingsReq::Set { theme, lang, keys } = req else { return Ok(()) };
        let mut cfg = self.res.config().clone();
        if let Some(t) = theme { cfg.theme = match t.as_str() { "dark" => Theme::Dark, "light" => Theme::Light, o => return Err(format!("unknown theme {o:?} (dark|light)")) } }
        if let Some(l) = lang { cfg.lang = quoin_core::lang::Lang::parse(&l).ok_or_else(|| format!("unknown language {l:?} (en|fr)"))? }
        if let Some(k) = keys { for (key, act) in &k { if crate::keymap::Action::from_name(act).is_none() { return Err(format!("unknown action {act:?} for key {key:?}")) } } cfg.keys = k }
        cfg.save().map_err(|e| format!("cannot write the config file: {e}"))?;
        let th = cfg.theme;
        quoin_core::lang::set_lang(cfg.lang);
        self.res.replace_config(cfg);
        self.apply_theme(ctx, th);
        Ok(())
    }

    fn act(&mut self, ctx: &egui::Context, a: Action) {
        use Action::*;
        let page = self.page_rows as i64;
        match a {
            Open => return self.pick_open(ctx),
            Save => return self.save_active(),
            SaveAs => return self.save_as_dialog(),
            CloseTab => { let i = self.ws.active; return self.close_tab(i) }
            NextTab => { if !self.ws.docs.is_empty() { self.ws.active = (self.ws.active + 1) % self.ws.docs.len() } return }
            PrevTab => { if !self.ws.docs.is_empty() { self.ws.active = (self.ws.active + self.ws.docs.len() - 1) % self.ws.docs.len() } return }
            Find => { self.bar = Some((Bar::Find, true)); return }
            Filter => { self.bar = Some((Bar::Filter, true)); return }
            ToggleTheme => { let th = if self.theme == Theme::Dark { Theme::Light } else { Theme::Dark }; self.apply_theme(ctx, th); return }
            ToggleErrors => { self.errors_open = !self.errors_open; return }
            Help => { self.dialog = Some(Dialog::Help); return }
            PanelReplace => { self.registry.open("replace"); return }
            PanelExport => { self.registry.open("export"); return }
            PanelSettings => { self.registry.open("settings"); return }
            PanelTypes => { self.registry.open("types"); return }
            PanelStats => { self.registry.open("stats"); return }
            PanelGroupBy => { self.registry.open("groupby"); return }
            PanelDiff => { self.registry.open("diff"); return }
            Escape => { if self.dialog.is_some() { self.dialog = Option::None } else if self.bar.is_some() { self.bar = Option::None } else if let Some(d) = self.ws.cur() { d.goto(d.cursor().0, d.cursor().1, false) } return }
            Action::None => return,
            _ => {}
        }
        let Some(d) = self.ws.cur() else { return };
        let r: Result<(), GuiError> = (|| {
            match a {
                MoveUp => d.move_cursor(-1, 0, false), MoveDown => d.move_cursor(1, 0, false), MoveLeft => d.move_cursor(0, -1, false), MoveRight => d.move_cursor(0, 1, false),
                ExtendUp => d.move_cursor(-1, 0, true), ExtendDown => d.move_cursor(1, 0, true), ExtendLeft => d.move_cursor(0, -1, true), ExtendRight => d.move_cursor(0, 1, true),
                PageUp => d.move_cursor(-page, 0, false), PageDown => d.move_cursor(page, 0, false),
                RowStart => d.goto(d.cursor().0, 0, false), RowEnd => d.goto(d.cursor().0, usize::MAX, false),
                FirstRow => d.goto(0, d.cursor().1, false), LastRow => d.goto(usize::MAX, d.cursor().1, false),
                SelectAll => d.select_all(),
                Edit => d.begin_edit(Option::None)?,
                Delete => d.clear_selection()?,
                Copy => { let s = d.copy_selection(); ctx.copy_text(s) }
                Cut => { let s = d.copy_selection(); ctx.copy_text(s); d.clear_selection()? }
                Paste => { /* handled through Event::Paste */ }
                Undo => { if !d.undo() { d.set_status(t("st.no_undo")) } }
                Redo => { if !d.redo() { d.set_status(t("st.no_redo")) } }
                FindNext => { if let Some((p, f)) = d.last_search() { d.start_find(&p, f)? } }
                FindPrev => { if let Some((p, f)) = d.last_search() { d.start_find(&p, !f)? } }
                ClearFilter => d.clear_filter(),
                InsertRowBelow => { d.insert_row(true)?; }
                InsertRowAbove => { d.insert_row(false)?; }
                DeleteRow => d.delete_rows()?, DuplicateRow => d.duplicate_row()?,
                MoveRowUp => d.move_row(-1)?, MoveRowDown => d.move_row(1)?,
                InsertColRight => d.insert_col(true)?, DeleteCol => d.delete_col()?, DuplicateCol => d.duplicate_col()?,
                SortAsc | SortDesc => { let j = d.cursor().1; let k = Self::guess_kind(d, j); d.start_sort(j, k, a == SortDesc)? }
                _ => {}
            }
            Ok(())
        })();
        if let Err(e) = r { d.set_status(e.text()) }
        d.reveal = true;
    }

    fn close_tab(&mut self, i: usize) {
        if self.ws.request_close(i) == CloseOutcome::NeedsConfirm { self.dialog = Some(Dialog::ConfirmClose(i)) }
    }

    fn ui_menu(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let mut act: Option<Action> = None;
        egui::MenuBar::new().ui(ui, |ui| { ui.horizontal_wrapped(|ui| { // wraps at narrow widths so every menu stays reachable (design review item 4)
            ui.menu_button(t("menu.file"), |ui| {
                if ui.button(crate::theme::icon_label(ph::FOLDER_OPEN, t("m.open"))).clicked() { act = Some(Action::Open); ui.close() }
                if ui.button(crate::theme::icon_label(ph::FLOPPY_DISK, t("m.save"))).clicked() { act = Some(Action::Save); ui.close() }
                if ui.button(t("m.saveas")).clicked() { act = Some(Action::SaveAs); ui.close() }
                if ui.button(t("m.closetab")).clicked() { act = Some(Action::CloseTab); ui.close() }
                if ui.button(t("m.quit")).clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); ui.close() }
            });
            ui.menu_button(t("menu.edit"), |ui| {
                for (l, a) in [(t("m.undo"), Action::Undo), (t("m.redo"), Action::Redo), (t("m.copy"), Action::Copy), (t("m.cut"), Action::Cut), (t("m.selall"), Action::SelectAll), (t("m.find"), Action::Find), (t("m.filter"), Action::Filter), (t("m.clearfilter"), Action::ClearFilter),
                    (t("m.rowbelow"), Action::InsertRowBelow), (t("m.rowabove"), Action::InsertRowAbove), (t("m.delrow"), Action::DeleteRow), (t("m.duprow"), Action::DuplicateRow),
                    (t("m.colright"), Action::InsertColRight), (t("m.delcol"), Action::DeleteCol), (t("m.sortasc"), Action::SortAsc), (t("m.sortdesc"), Action::SortDesc)] {
                    let icon = match a { Action::Undo => ph::ARROW_COUNTER_CLOCKWISE, Action::Redo => ph::ARROW_CLOCKWISE, Action::Find => ph::MAGNIFYING_GLASS, Action::Filter => ph::FUNNEL, _ => "" };
                    if ui.button(if icon.is_empty() { egui::WidgetText::from(l.to_string()) } else { crate::theme::icon_label(icon, l).into() }).clicked() { act = Some(a); ui.close() }
                }
            });
            ui.menu_button(t("menu.format"), |ui| {
                let Some(d) = self.ws.cur() else { return };
                let mut r: Result<(), GuiError> = Ok(());
                for (l, b) in [(t("m.d_comma"), b','), (t("m.d_semi"), b';'), (t("m.d_tab"), b'\t'), (t("m.d_pipe"), b'|')] {
                    if ui.selectable_label(d.table().dialect().delim == b, l).clicked() { r = d.set_delimiter(b); ui.close() }
                }
                ui.separator();
                for (l, e) in [(t("m.e_utf8"), Encoding::Utf8), (t("m.e_utf8bom"), Encoding::Utf8Bom), (t("m.e_u16le"), Encoding::Utf16Le), (t("m.e_u16be"), Encoding::Utf16Be)] {
                    if ui.selectable_label(d.table().encoding() == e, l).clicked() { r = d.set_encoding(e); ui.close() }
                }
                ui.separator();
                for (l, e) in [(t("m.eol_lf"), Eol::Lf), (t("m.eol_crlf"), Eol::CrLf), (t("m.eol_cr"), Eol::Cr)] {
                    if ui.selectable_label(d.table().default_eol() == e, l).clicked() { r = d.set_eol(e); ui.close() }
                }
                ui.separator();
                let h = d.table().dialect().header;
                if ui.selectable_label(h, t("m.header")).clicked() { r = d.set_header(!h); ui.close() }
                let aq = d.table().dialect().always_quote;
                if ui.selectable_label(aq, t("m.alwaysquote")).clicked() { r = d.set_always_quote(!aq); ui.close() }
                if let Err(e) = r { d.set_status(e.text()) }
            });
            ui.menu_button(t("menu.view"), |ui| {
                if ui.button(t("m.theme")).clicked() { act = Some(Action::ToggleTheme); ui.close() }
                if ui.button(t("m.errpanel")).clicked() { act = Some(Action::ToggleErrors); ui.close() }
                if let Some(d) = self.ws.cur() { if ui.button(t("m.showcols")).clicked() { d.show_all_cols(); ui.close() } if ui.button(t("m.unfreeze")).clicked() { d.set_frozen(0); ui.close() } }
            });
            #[cfg(feature = "control")]
            if self.control.is_some() { if let Some(d) = self.ws.cur() { crate::theme::check(ui, &mut d.agent_write, t("agent.allow_write")); } }
            for id in self.registry.ids() { let title = self.registry.title(id).unwrap_or_default(); if ui.selectable_label(self.registry.is_open(id), title).clicked() { self.registry.toggle(id); } }
            #[cfg(feature = "sql")]
            if ui.selectable_label(self.sql.1, crate::theme::icon_label(ph::DATABASE, "SQL")).clicked() { self.sql.1 = !self.sql.1 }
            #[cfg(feature = "ai")]
            if let Some((_, open)) = self.ai.as_mut() { if ui.selectable_label(*open, crate::theme::icon_label(ph::SPARKLE, t("app.ai_btn"))).clicked() { *open = !*open } }
            ui.menu_button(t("menu.help"), |ui| { if ui.button(t("m.help")).clicked() { act = Some(Action::Help); ui.close() } });
        }); });
        if let Some(a) = act { self.act(ctx, a) }
    }

    fn ui_tabs(&mut self, ui: &mut egui::Ui) {
        let mut close: Option<usize> = None;
        let mut select: Option<usize> = None;
        let mut swap: Option<(usize, usize)> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let pal = self.pal;
            for (i, d) in self.ws.docs.iter().enumerate() {
                let active = i == self.ws.active;
                let dirty = d.is_dirty();
                let name = d.title(); let name = name.strip_suffix(" *").unwrap_or(&name).to_string();
                let fg = if active { pal.text } else { pal.dim };
                let galley = ui.painter().layout_no_wrap(name, egui::FontId::proportional(13.5), fg);
                let mod_g = dirty.then(|| ui.painter().layout_no_wrap(t("tab.modified").to_string(), egui::FontId::proportional(11.0), pal.dim));
                let w = 14.0 + galley.size().x + mod_g.as_ref().map_or(0.0, |g| 18.0 + g.size().x) + 8.0 + 16.0 + 8.0;
                let (rect, r) = ui.allocate_exact_size(egui::vec2(w, crate::theme::layout::TAB_H), egui::Sense::click_and_drag());
                let hover = r.hovered();
                let p = ui.painter();
                // redesign B+C: the active tab is a sheet joined to the page (rounded top, subtle outline, no bottom edge)
                let cr = egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
                if active { p.rect_filled(rect, cr, pal.bg); let s = egui::Stroke::new(1.0, pal.border_subtle); p.line(vec![rect.left_bottom(), rect.left_top() + egui::vec2(0.0, 8.0), rect.left_top() + egui::vec2(8.0, 0.0), rect.right_top() - egui::vec2(8.0, 0.0), rect.right_top() + egui::vec2(0.0, 8.0), rect.right_bottom()], s); }
                else if hover { p.rect_filled(rect, cr, pal.bg_hover); }
                let mut x = rect.left() + 14.0;
                p.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley.clone(), fg);
                x += galley.size().x;
                if let Some(g) = mod_g { x += 8.0; p.circle_filled(egui::pos2(x + 3.0, rect.center().y), 3.0, pal.warn); x += 10.0; p.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, pal.dim); }
                let xr = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), egui::vec2(20.0, 20.0));
                let xhov = ui.rect_contains_pointer(xr);
                if active || hover { ui.painter().text(xr.center(), egui::Align2::CENTER_CENTER, ph::X, egui::FontId::proportional(16.0), if xhov { pal.text } else { pal.dim }); }
                if r.clicked() { if (active || hover) && xhov { close = Some(i) } else { select = Some(i) } }
                if r.middle_clicked() { close = Some(i) }
                if r.drag_started() { self.drag_tab = Some(i) }
                if r.hovered() && ui.input(|x| x.pointer.any_released()) { if let Some(from) = self.drag_tab { if from != i { swap = Some((from, i)) } } }
            }
            for l in &self.loading { ui.spinner(); ui.label(tf("st.opening", &[("name", l.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()))])); }
        });
        if ui.input(|x| x.pointer.any_released()) { self.drag_tab = None }
        if let Some((a, b)) = swap { let d = self.ws.docs.remove(a); self.ws.docs.insert(b, d); self.ws.active = b }
        if let Some(i) = select { self.ws.active = i }
        if let Some(i) = close { self.close_tab(i) }
    }

    /// Left side bar (redesign B+C, ADR 0032): app mark, the open file's folder (CSV/TSV), then its columns with type icon and word.
    fn ui_sidebar(&mut self, ui: &mut egui::Ui) {
        use crate::theme::layout as l;
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 6.0, pal.accent_strong);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "q", egui::FontId::proportional(14.0), pal.on_accent_strong);
            ui.add_space(4.0);
            ui.label(RichText::new("quoin").strong().color(pal.text));
        });
        ui.add_space(10.0);
        let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let cur_path = self.ws.docs.get(self.ws.active).and_then(|d| d.path().map(|p| canon(p)));
        if let Some(cp) = &cur_path {
            let stale = self.side_files.as_ref().is_none_or(|(p, _, at)| p != cp || at.elapsed() > Duration::from_secs(3));
            if stale { self.side_files = Some((cp.clone(), crate::sidebar::folder_files(cp), Instant::now())) }
        } else { self.side_files = None }
        let mut open: Option<PathBuf> = None;
        if let (Some(cp), Some((_, files, _))) = (&cur_path, &self.side_files) {
            let folder = cp.parent().and_then(|d| d.file_name()).map_or(String::new(), |n| n.to_string_lossy().into_owned());
            ui.horizontal(|ui| { ui.add_space(8.0); ui.label(RichText::new(folder).size(12.0).strong().color(pal.dim)); });
            for f in files.iter().take(12) {
                let is_cur = f == cp;
                let name = f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), l::SIDEBAR_ITEM_H), egui::Sense::click());
                if is_cur || resp.hovered() { ui.painter().rect_filled(r, 6.0, pal.bg_hover); }
                ui.painter().text(egui::pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, ph::TABLE, egui::FontId::new(15.0, egui::FontFamily::Name("icons".into())), if is_cur { pal.accent } else { pal.dim });
                ui.painter().text(egui::pos2(r.left() + 31.0, r.center().y), Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), pal.text);
                if resp.clicked() && !is_cur { open = Some(f.clone()) }
            }
        }
        if let Some(p) = open {
            match self.ws.docs.iter().position(|d| d.path().map(|x| canon(x)) == Some(p.clone())) { Some(i) => self.ws.active = i, None => { let ctx = ui.ctx().clone(); self.start_open(&ctx, p, OpenOptions::default()) } }
        }
        let Some(d) = self.ws.docs.get_mut(self.ws.active) else { return };
        if d.is_sorting() { return }
        ui.add_space(14.0);
        ui.horizontal(|ui| { ui.add_space(8.0); ui.label(RichText::new(t("side.columns")).size(12.0).strong().color(pal.dim)); });
        let cur_col = d.cursor().1;
        let mut pick: Option<usize> = None;
        egui::ScrollArea::vertical().id_salt("side_cols").auto_shrink([false, false]).show_rows(ui, l::SIDEBAR_COL_H + 3.0, d.ncols(), |ui, range| {
            for j in range {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), l::SIDEBAR_COL_H), egui::Sense::click());
                if j == cur_col || resp.hovered() { ui.painter().rect_filled(r, 6.0, pal.bg_hover); }
                let icon = crate::sidebar::type_icon(d.col_kind(j));
                let word = d.type_label(j);
                let p = ui.painter();
                p.text(egui::pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, icon, egui::FontId::monospace(11.0), pal.dim);
                let ww = p.layout_no_wrap(word, egui::FontId::proportional(12.0), pal.dim);
                let name_w = r.width() - 42.0 - ww.size().x - 12.0;
                let name = crate::grid::ellipsize(ui.ctx(), &d.header_label(j), 13.0, name_w);
                p.text(egui::pos2(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), if d.header(j).is_empty() { pal.dim } else { pal.text });
                p.galley(egui::pos2(r.right() - 8.0 - ww.size().x, r.center().y - ww.size().y / 2.0), ww, pal.dim);
                if resp.clicked() { pick = Some(j) }
            }
        });
        if let Some(j) = pick { d.select_col(j); d.reveal = true }
    }

    /// File header (redesign B+C): file name as a title, chips (Strict, encoding · delimiter · line ends, rows), then Filter / Group / Stats.
    fn ui_file_header(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        use crate::theme::layout as l;
        let pal = self.pal;
        let Some(d) = self.ws.docs.get(self.ws.active) else { return };
        let mut act: Option<Action> = None; let mut toggle: Option<&'static str> = None;
        let name = d.title(); let name = name.strip_suffix(" *").unwrap_or(&name).to_string();
        let (icon, word, fg, bg) = match d.badge() {
            Badge::Strict => (ph::CHECK, t("st.strict").to_string(), pal.ok, pal.ok_bg),
            Badge::StrictErrors(n) => (ph::X_CIRCLE, format!("{} \u{b7} {}", t("st.strict"), if n == 1 { t("st.problem1").to_string() } else { tf("st.problems", &[("n", fmt_n(n))]) }), pal.error, pal.error_bg),
            Badge::Indexing(p) => (ph::CIRCLE_NOTCH, format!("{} \u{b7} {} {p} %", t("st.strict"), t("status.indexing")), pal.info, pal.info_bg),
            Badge::Lenient(f) => (ph::WARNING, format!("{} ({f})", t("st.lenient")), pal.warn, pal.warn_bg),
        };
        let badge = format!("{icon} {word}");
        let tb = d.table();
        let delim = match tb.dialect().delim { b',' => t("hdr.comma").to_string(), b';' => t("hdr.semicolon").to_string(), b'\t' => t("hdr.tab").to_string(), b'|' => t("hdr.pipe").to_string(), c => format!("'{}'", c as char) };
        let fmt = format!("{} \u{b7} {delim} \u{b7} {}", tb.encoding().name(), tb.default_eol().name());
        drop(tb);
        let rows = tf("hdr.rows", &[("n", fmt_n(d.nrows()))]);
        // the header wraps only when its one-row width does not fit (design review item 4): chips move down, Filter / Group / Stats get their own row
        let w = |s: &str, f: egui::FontId| ui.painter().layout_no_wrap(s.to_string(), f, pal.text).size().x;
        let body = egui::TextStyle::Button.resolve(ui.style());
        let need = w(&name, egui::FontId::proportional(l::HEADER_TITLE)) + 16.0
            + [&badge, &fmt, &rows].iter().map(|c| w(c, egui::FontId::proportional(12.0)) + 28.0).sum::<f32>()
            + [t("hdr.filter"), t("hdr.group"), t("hdr.stats")].iter().map(|b| w(b, body.clone()) + 8.0 + 2.0 * ui.spacing().button_padding.x).sum::<f32>() + 24.0;
        let narrow = ui.available_width() < need;
        let mut buttons = |ui: &mut egui::Ui, act: &mut Option<Action>, toggle: &mut Option<&'static str>, rtl: bool| {
            let b = |ui: &mut egui::Ui, s: &str| ui.add(egui::Button::new(RichText::new(s).color(pal.dim)).frame(false).min_size(egui::vec2(0.0, 30.0))).clicked();
            let order: [(&str, u8); 3] = if rtl { [(t("hdr.stats"), 2), (t("hdr.group"), 1), (t("hdr.filter"), 0)] } else { [(t("hdr.filter"), 0), (t("hdr.group"), 1), (t("hdr.stats"), 2)] };
            for (s, k) in order { if b(ui, s) { match k { 0 => *act = Some(Action::Filter), 1 => *toggle = Some("groupby"), _ => *toggle = Some("stats") } } }
        };
        let row = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| { if narrow { ui.horizontal_wrapped(|ui| add(ui)); } else { ui.horizontal(|ui| add(ui)); } };
        row(ui, &mut |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add(egui::Label::new(RichText::new(name.clone()).size(l::HEADER_TITLE).strong().color(pal.text)).truncate());
            ui.add_space(8.0);
            let chip = |ui: &mut egui::Ui, text: String, fg: egui::Color32, bg: egui::Color32, strong: bool| {
                // narrow window: a chip that does not fit starts the next row (a Frame is only sized after its content)
                let need = ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(12.0), fg).size().x + 20.0;
                if narrow && ui.available_size_before_wrap().x < need { ui.end_row() }
                egui::Frame::new().fill(bg).corner_radius(l::CHIP_H / 2.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                    let rt = RichText::new(text).size(12.0).color(fg); ui.add(egui::Label::new(if strong { rt.strong() } else { rt }).wrap_mode(egui::TextWrapMode::Extend));
                }).response
            };
            chip(ui, badge.clone(), fg, bg, true);
            chip(ui, fmt.clone(), pal.text, pal.chip_bg, false);
            chip(ui, rows.clone(), pal.text, pal.chip_bg, false);
            if !narrow { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| buttons(ui, &mut act, &mut toggle, true)); }
        });
        if narrow { ui.horizontal(|ui| buttons(ui, &mut act, &mut toggle, false)); }
        if let Some(id) = toggle { self.registry.toggle(id); }
        if let Some(a) = act { self.act(ctx, a) }
    }

    fn ui_bar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let Some((kind, focus)) = self.bar else { return };
        let mut run = false; let mut close = false; let mut next = false;
        ui.horizontal(|ui| {
            ui.label(if kind == Bar::Find { t("f.find") } else { t("f.filter") });
            let r = ui.add(egui::TextEdit::singleline(&mut self.bar_text).desired_width(320.0).id(egui::Id::new("bar_text")));
            if focus { r.request_focus(); self.bar = Some((kind, false)) }
            if r.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) { run = true; r.request_focus() }
            if r.has_focus() && ctx.input(|i| i.key_pressed(Key::Escape)) { close = true }
            if kind == Bar::Filter { crate::theme::check(ui, &mut self.bar_col_scope, t("app.col_scope")); }
            if ui.button(if kind == Bar::Find { t("f.next") } else { t("f.apply") }).clicked() { run = true }
            if kind == Bar::Find && ui.button(t("f.prev")).clicked() { next = true }
            if kind == Bar::Filter && ui.button(t("f.clear")).clicked() { if let Some(d) = self.ws.cur() { d.clear_filter() } }
            if ui.button("x").clicked() { close = true }
        });
        if let Some(d) = self.ws.cur() {
            if run && !self.bar_text.is_empty() {
                let res = match kind {
                    Bar::Find => d.start_find(&self.bar_text, true),
                    Bar::Filter => { let col = if self.bar_col_scope { Some(d.cursor().1) } else { Option::None }; d.start_filter(&self.bar_text, col) }
                };
                if let Err(e) = res { d.set_status(e.text()) }
            }
            if next { let _ = d.start_find(&self.bar_text, false); }
        }
        if close { self.bar = None }
    }

    fn ui_status(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.ws.docs.get(self.ws.active) else { ui.label(t("empty.drop")); return };
        if d.is_sorting() { ui.horizontal(|ui| { ui.spinner(); ui.label(t("job.sort")); }); return }
        #[cfg(feature = "control")]
        let mut agent_cancel = false;
        let mut open_problems = false;
        ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
        ui.style_mut().visuals.override_text_color = Some(pal.dim);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            // redesign B+C: status = colour + icon + word, never colour alone
            let (strict_txt, strict_col, tip) = match d.badge() {
                Badge::Lenient(f) => (format!("{} {}", ph::WARNING, t("st.lenient")), pal.warn, format!("LENIENT({f})")),
                Badge::Indexing(p) => (format!("{} {} {p} %", ph::CIRCLE_NOTCH, t("status.indexing")), pal.info, t("load.readonly").to_string()),
                Badge::StrictErrors(_) => (format!("{} {}", ph::CHECK, t("st.strict")), pal.ok, t("tip.strict_err").to_string()),
                Badge::Strict => (format!("{} {}", ph::CHECK, t("st.strict")), pal.ok, t("tip.strict_ok").to_string()),
            };
            ui.label(RichText::new(strict_txt).color(strict_col).strong()).on_hover_text(tip);
            let ne = d.error_count();
            if ne > 0 && ui.add(egui::Label::new(RichText::new(format!("{} {}", ph::X, if ne == 1 { t("st.problem1").to_string() } else { tf("st.problems", &[("n", fmt_n(ne))]) })).color(pal.error).strong()).sense(egui::Sense::click())).clicked() { open_problems = true }
            let t_ = d.table();
            let n = d.nrows();
            if d.hidden_count() > 0 { ui.label(tf("st.hidden", &[("n", d.hidden_count().to_string())]).trim().to_string()); }
            let (r, c) = d.cursor();
            if n > 0 { ui.label(tf("st.cell", &[("r", fmt_n(d.trow(r) + 1 - t_.header_rows())), ("col", d.header_label(c))])); }
            drop(t_);
            #[cfg(feature = "control")]
            if let Some(h) = self.control.as_ref().filter(|h| h.agent_connected()) {
                ui.separator();
                ui.label(RichText::new(format!(" {} ", t("agent.connected"))).color(pal.info).background_color(pal.info_bg).strong()).on_hover_text(h.agent_name().unwrap_or_default());
            }
            #[cfg(feature = "control")]
            if let Some(name) = self.control.as_ref().and_then(|h| h.running()) {
                ui.separator();
                ui.spinner();
                ui.label(format!("{} : {name}", t("agent.busy")));
                if ui.small_button(t("job.cancel")).clicked() { agent_cancel = true }
            }
            if let Some(f) = d.filter_active() { ui.separator(); ui.label(RichText::new(tf("st.filter", &[("f", f.to_string())])).color(pal.accent)); }
            if let Some((k, frac)) = d.job_progress() {
                ui.separator();
                ui.add(egui::ProgressBar::new(frac).desired_width(220.0).desired_height(14.0).text(match k { JobKind::Filter => t("job.filter"), JobKind::Find => t("job.find"), JobKind::Sort => t("job.sort"), JobKind::Save => t("job.save"), JobKind::Key => t("job.key") }));
                if ui.small_button(t("job.cancel")).clicked() { self.cancel_job = true }
            }
            #[cfg(feature = "sql")]
            {
                let prog = quoin_query::cache::cache_progress();
                if let Some(msg) = crate::cache_status::cache_status(prog, quoin_query::cache::last_cache_event()) {
                    ui.separator();
                    if let Some((done, total)) = prog { ui.add(egui::ProgressBar::new((done as f32 / total.max(1) as f32).min(0.99)).desired_width(300.0).desired_height(14.0).text(msg)); ui.ctx().request_repaint_after(std::time::Duration::from_millis(250)); }
                    else { ui.label(RichText::new(msg).color(pal.warn)); }
                }
            }
            if !d.status().is_empty() { ui.separator(); ui.label(RichText::new(d.status()).color(pal.dim)); }
            if let Some(e) = &self.cfg_error { ui.separator(); ui.label(RichText::new(e).color(pal.error)); }
            let edits = d.table().undo_depth();
            let dirty = d.is_dirty();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                if dirty && edits > 0 { ui.label(RichText::new(format!("{} : {edits} {}", t("tab.modified"), if edits == 1 { t("st.edit1") } else { t("st.editn") })).color(pal.warn)); }
                else if dirty { ui.label(RichText::new(t("tab.modified")).color(pal.warn)); }
                else { ui.label(t("st.clean")); }
                // narrow window: the note gives way rather than run over the left-hand status (design review item 4)
                let note = ui.painter().layout_no_wrap(t("st.bytes").to_string(), egui::TextStyle::Body.resolve(ui.style()), pal.dim).size().x;
                if ui.available_width() >= note + 18.0 { ui.label(t("st.bytes")); }
            });
        });
        #[cfg(feature = "control")]
        if agent_cancel { if let Some(h) = self.control.as_mut() { h.cancel_running() } }
        if open_problems { self.errors_open = true }
    }

    fn ui_banner(&mut self, root: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.ws.docs.get(self.ws.active) else { return };
        if d.is_sorting() { return }
        if d.disk_changed().is_some() {
            let mut reload = false;
            egui::Panel::top("banner_disk").frame(egui::Frame::NONE.fill(pal.error_bg).inner_margin(egui::Margin::symmetric(10, 6))).show(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("\u{d7}").color(pal.error).strong());
                    ui.label(RichText::new(t("banner.disk")).color(pal.error).strong());
                    if ui.button(t("banner.reopen")).clicked() { reload = true }
                });
            });
            if reload { let i = self.ws.active; if let Some(p) = self.ws.docs.get(i).and_then(|d| d.path().map(|p| p.to_path_buf())) { self.close_tab(i); self.start_open(&root.ctx().clone(), p, OpenOptions::default()) } }
            return;
        }
        let Badge::StrictErrors(n) = d.badge() else { return };
        let (mut see, mut rep) = (false, false);
        egui::Panel::top("banner").frame(egui::Frame::NONE.fill(pal.error_bg).inner_margin(egui::Margin::symmetric(10, 6))).show(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("\u{d7}").color(pal.error).strong());
                ui.label(RichText::new(tn("banner.readonly", n)).color(pal.error).strong());
                ui.label(RichText::new(t("banner.save")).color(pal.error));
                if ui.button(t("banner.see")).clicked() { see = true }
                if ui.button(t("banner.repair")).clicked() { rep = true }
            });
        });
        if see { self.errors_open = true }
        if rep { self.errors_open = true; if let Some(c) = self.ws.docs.get(self.ws.active).and_then(|d| d.error_groups().into_iter().find(|g| g.repair.is_some()).map(|g| g.class.to_string())) { self.dialog = Some(Dialog::Repair(c)) } }
    }

    fn dock_title(&self, tab: DockTab) -> String {
        match tab {
            DockTab::Grid => t("tab.grid").to_string(), // the file name is in the app tab row (design/pass-1.md item 2)
            DockTab::Errors => { let n = self.ws.docs.get(self.ws.active).map_or(0, |d| d.error_count()); format!("{}  {}", t("tab.problems"), fmt_n(n)) }
            DockTab::Sql => "SQL".into(),
            DockTab::Ai => format!("{}  {}", ph::SPARKLE, t("app.ai_btn")),
            DockTab::Panel(id) => self.registry.title(id).unwrap_or_else(|| id.to_string()),
        }
    }
    fn dock_tab_ui(&mut self, ui: &mut egui::Ui, tab: DockTab, out: &mut GridOut) {
        let pal = self.pal; let cw = self.char_w; let active = self.ws.active;
        match tab {
            DockTab::Grid => match self.ws.docs.get_mut(active) {
                Some(d) if d.is_sorting() => { ui.vertical_centered(|ui| { ui.add_space(ui.available_height() / 3.0); ui.horizontal(|ui| { ui.spinner(); ui.label(RichText::new(t("job.sort")).size(18.0)); }); if ui.button(t("job.cancel")).clicked() { self.cancel_job = true } }); }
                Some(d) => {
                    self.page_rows = ((ui.available_height() - 60.0) / ROW_H).max(1.0) as usize;
                    grid::show(ui, d, &pal, cw, out);
                }
                None => { ui.centered_and_justified(|ui| { if self.loading.is_empty() { ui.label(RichText::new(t("empty.big")).size(20.0).color(pal.dim)); } else { ui.spinner(); } }); }
            },
            DockTab::Errors => self.errors_body(ui),
            DockTab::Sql => {
                #[cfg(feature = "sql")]
                { let docs: Vec<&crate::model::Doc> = self.ws.docs.iter().collect(); if let Some(p) = self.sql.0.as_mut() { p.body(ui, &pal, &docs) } }
            }
            DockTab::Ai => {
                #[cfg(feature = "ai")]
                if let Some((panel, _)) = self.ai.as_mut() {
                    match panel.body(ui, &pal, self.ws.docs.get(active)) {
                        Some(crate::ai_panel::AiAction::UseAsFilter(p)) => { self.bar_text = p; self.bar = Some((Bar::Filter, true)) }
                        Some(crate::ai_panel::AiAction::Close) => { if let Some((_, open)) = self.ai.as_mut() { *open = false } }
                        None => {}
                    }
                }
            }
            DockTab::Panel(id) => {
                let ev = egui::ScrollArea::vertical().id_salt(("panel_scroll", id)).auto_shrink([false, false]).show(ui, |ui| self.registry.show(id, ui, &pal, self.ws.docs.get_mut(active))).inner;
                for e in ev {
                    use crate::panels::PanelEvent as E;
                    match e {
                        E::Edited(_) => { if let Some(d) = self.ws.docs.get_mut(active) { d.external_touch() } }
                        E::Status(s) => { if let Some(d) = self.ws.docs.get_mut(active) { d.set_status(s) } }
                        E::Goto(r, c) => { if let Some(d) = self.ws.docs.get_mut(active) { d.goto(r, c, false); d.reveal = true } }
                        E::ApplyConfig(cfg) => { let ctx = ui.ctx().clone(); let th = cfg.theme; match cfg.save() { Ok(()) => { quoin_core::lang::set_lang(cfg.lang); self.res.replace_config(cfg); self.apply_theme(&ctx, th) } Err(e) => { if let Some(d) = self.ws.docs.get_mut(active) { d.set_status(format!("config: {e}")) } } } }
                        E::OpenFile(p) => { let ctx = ui.ctx().clone(); self.start_open(&ctx, p, OpenOptions::default()) }
                        E::Close => {}
                    }
                }
            }
        }
    }
    /// Menu entry for every registered panel (View menu).
    pub fn register_panel(&mut self, p: Box<dyn crate::panels::Panel>) { self.registry.add(p) }

    fn errors_body(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let Some(d) = self.ws.docs.get_mut(self.ws.active) else { return };
        if d.is_sorting() || d.error_count() == 0 || !self.errors_open { return }
        let groups = d.error_groups();
        let errs = d.errors();
        let total = d.error_count();
        let mut jump: Option<usize> = None; let mut repair: Option<String> = None;
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("\u{d7} {} {total}", t("errors.title"))).color(pal.error).strong());
                if total > errs.len() { ui.label(RichText::new(format!("{} {} {total}", errs.len(), t("errors.truncated"))).color(pal.dim)); }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for g in &groups {
                    let head = format!("{} \u{b7} {}", g.count, t(&format!("class.{}", g.class)));
                    egui::CollapsingHeader::new(RichText::new(head).strong()).id_salt(g.class).default_open(true).show(ui, |ui| {
                        if g.repair.is_some() && ui.small_button(t("errors.repair")).clicked() { repair = Some(g.class.to_string()) }
                        for &i in g.indices.iter().take(300) {
                            let r = ui.add(egui::Label::new(RichText::new(errs[i].to_string()).monospace()).sense(egui::Sense::click()));
                            if r.clicked() { jump = Some(i) }
                            if r.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand) }
                        }
                    });
                }
            });
        }
        if let Some(i) = jump { if let Some(d) = self.ws.cur() { d.jump_to_error(i); d.reveal = true } }
        if let Some(c) = repair { self.dialog = Some(Dialog::Repair(c)) }
    }

    fn ui_dialog(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.dialog.take() else { return };
        let mut keep: Option<Dialog> = None;
        match dlg {
            #[cfg(feature = "control")]
            Dialog::AgentOpen(path) => {
                let mut res: Option<bool> = None;
                egui::Window::new(t("agent.ask_title")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label(t("agent.ask_body"));
                    ui.label(RichText::new(path.display().to_string()).monospace());
                    ui.horizontal(|ui| { if ui.button(t("agent.refuse")).clicked() { res = Some(false) } if ui.button(t("agent.allow")).clicked() { res = Some(true) } });
                });
                match res {
                    None => keep = Some(Dialog::AgentOpen(path)),
                    Some(allow) => {
                        let mut allow = allow;
                        if allow {
                            match Doc::open(&path, &OpenOptions::default()) { Ok(d) => self.ws.add(d), Err(e) => { allow = false; self.dialog = Some(Dialog::Message(format!("{}: {e}", path.display()))) } }
                        }
                        if let Some(h) = self.control.as_mut() { h.complete_open(allow, &mut self.ws.docs) }
                    }
                }
            }
            #[cfg(feature = "control")]
            Dialog::AgentSettings(desc) => {
                let mut res: Option<bool> = None;
                egui::Window::new(t("agent.settings_title")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label(t("agent.settings_body"));
                    ui.label(RichText::new(&desc).monospace());
                    ui.horizontal(|ui| { if ui.button(t("agent.refuse")).clicked() { res = Some(false) } if ui.button(t("agent.allow")).clicked() { res = Some(true) } });
                });
                match res {
                    None => keep = Some(Dialog::AgentSettings(desc)),
                    Some(allow) => {
                        let req = self.control.as_ref().and_then(|h| h.pending_settings().cloned());
                        let answer = match (allow, req) {
                            (false, _) => Err("the user declined to change the settings".to_string()),
                            (true, Some(r)) => self.apply_settings(ctx, r).map(|_| self.settings_page()),
                            (true, None) => Err("no settings request".to_string()),
                        };
                        if let Some(h) = self.control.as_mut() { h.answer_settings(answer) }
                    }
                }
            }
            Dialog::Help => {
                let mut open = true;
                egui::Window::new(t("help.title")).open(&mut open).default_size([520.0, 560.0]).show(ctx, |ui| {
                    ui.label(t("help.l1"));
                    ui.label(t("help.l2"));
                    ui.label(t("help.l3"));
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui::Grid::new("keys").striped(true).show(ui, |ui| {
                            for (k, a) in self.res.help_lines() { ui.label(RichText::new(k).monospace()); ui.label(a); ui.end_row(); }
                        });
                    });
                });
                if open { keep = Some(Dialog::Help) }
            }
            Dialog::Repair(class) => {
                let rows = self.ws.docs.get(self.ws.active).map(|d| d.repair_preview(&class)).unwrap_or_default();
                let accept = matches!(class.as_str(), "invalid_utf8" | "encoding_mismatch");
                let mut res: Option<bool> = None;
                egui::Window::new(format!("{} \u{b7} {}", t("repair.title"), t(&format!("class.{class}")))).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).default_width(640.0).show(ctx, |ui| {
                    if accept { ui.label(t("repair.accept_note")); }
                    ui.label(RichText::new(format!("{} ({})", t("repair.preview"), rows.len())).strong());
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        egui::Grid::new("preview").striped(true).show(ui, |ui| {
                            ui.label(RichText::new(t("repair.loc")).weak()); ui.label(RichText::new(t("repair.before")).weak()); ui.label(RichText::new(t("repair.after")).weak()); ui.end_row();
                            for r in &rows { ui.label(RichText::new(&r.loc).monospace()); ui.label(RichText::new(&r.before).monospace().color(self.pal.error)); ui.label(RichText::new(&r.after).monospace().color(self.pal.ok)); ui.end_row(); }
                        });
                    });
                    ui.horizontal(|ui| { if ui.button(t("repair.apply")).clicked() { res = Some(true) } if ui.button(t("repair.cancel")).clicked() { res = Some(false) } });
                });
                match res {
                    Some(true) => { if let Some(d) = self.ws.cur() { let n = d.apply_repair(&class); d.set_status(format!("{n} {}", t("repair.applied"))) } }
                    Some(false) => {}
                    None => keep = Some(Dialog::Repair(class)),
                }
            }
            Dialog::SaveRefused(n) => {
                let mut res: Option<u8> = None;
                egui::Window::new(t("dlg.save_refused")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).show(ctx, |ui| {
                    ui.label(tf("save.refused", &[("n", n.to_string())]));
                    ui.horizontal(|ui| { if ui.button(t("banner.see")).clicked() { res = Some(0) } if ui.button(t("banner.repair")).clicked() { res = Some(1) } if ui.button(t("d.cancel")).clicked() { res = Some(2) } });
                });
                match res {
                    Some(0) => self.errors_open = true,
                    Some(1) => { self.errors_open = true; if let Some(c) = self.ws.docs.get(self.ws.active).and_then(|d| d.error_groups().into_iter().find(|g| g.repair.is_some()).map(|g| g.class.to_string())) { keep = Some(Dialog::Repair(c)) } }
                    Some(_) => {}
                    None => keep = Some(Dialog::SaveRefused(n)),
                }
            }
            Dialog::Message(m) => {
                let mut open = true;
                egui::Window::new("quoin").open(&mut open).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| { ui.label(&m); });
                if open { keep = Some(Dialog::Message(m)) }
            }
            Dialog::Delimiter { path, mut opts, mut text } => {
                let mut result: Option<bool> = None;
                egui::Window::new(t("dlg.delim_title")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).show(ctx, |ui| {
                    ui.label(tf("dlg.delim_unknown", &[("path", path.display().to_string())]));
                    ui.horizontal(|ui| {
                        ui.label(t("d.delim"));
                        ui.add(egui::TextEdit::singleline(&mut text).desired_width(40.0));
                        for (l, c) in [(t("delim.comma"), ","), (t("delim.semicolon"), ";"), (t("delim.tab"), "\t"), (t("delim.pipe"), "|")] { if ui.small_button(l).clicked() { text = c.to_string() } }
                    });
                    ui.horizontal(|ui| { if ui.button(t("d.open")).clicked() { result = Some(true) } if ui.button(t("d.cancel")).clicked() { result = Some(false) } });
                });
                match result {
                    Some(true) => { if let Some(c) = text.chars().next().filter(|c| c.is_ascii()) { opts.delimiter = Some(c as u8); self.start_open(ctx, path, opts) } }
                    Some(false) => {}
                    None => keep = Some(Dialog::Delimiter { path, opts, text }),
                }
            }
            Dialog::ConfirmClose(i) => {
                let mut res: Option<u8> = None;
                let title = self.ws.docs.get(i).map(|d| d.title()).unwrap_or_default();
                egui::Window::new(t("dlg.unsaved_title")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).show(ctx, |ui| {
                    ui.label(tf("dlg.unsaved_one", &[("title", title.to_string())]));
                    ui.horizontal(|ui| { if ui.button(t("d.save")).clicked() { res = Some(0) } if ui.button(t("d.discard")).clicked() { res = Some(1) } if ui.button(t("d.cancel")).clicked() { res = Some(2) } });
                });
                match res {
                    Some(0) => { if let Some(d) = self.ws.docs.get_mut(i) { match d.save() { Ok(()) => self.ws.close_forced(i), Err(GuiError::NeedPath) => { self.ws.active = i; self.save_as_dialog(); if !self.ws.docs.get(i).is_some_and(|d| d.is_dirty()) { self.ws.close_forced(i) } } Err(e) => d.set_status(e.text()) } } }
                    Some(1) => self.ws.close_forced(i),
                    Some(_) => {}
                    None => keep = Some(Dialog::ConfirmClose(i)),
                }
            }
            Dialog::ConfirmQuit => {
                let mut res: Option<u8> = None;
                let titles = self.ws.dirty_titles().join(", ");
                egui::Window::new(t("dlg.unsaved_title")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).show(ctx, |ui| {
                    ui.label(format!("{} {titles}", t("d.unsaved")));
                    ui.horizontal(|ui| { if ui.button(t("d.saveall")).clicked() { res = Some(0) } if ui.button(t("d.quitnosave")).clicked() { res = Some(1) } if ui.button(t("d.cancel")).clicked() { res = Some(2) } });
                });
                match res {
                    Some(0) => { let mut ok = true; for d in self.ws.docs.iter_mut().filter(|d| d.is_dirty()) { if let Err(e) = d.save() { d.set_status(e.text()); ok = false } } if ok { self.quit_ok = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close) } }
                    Some(1) => { self.quit_ok = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close) }
                    Some(_) => {}
                    None => keep = Some(Dialog::ConfirmQuit),
                }
            }
            Dialog::Conflict(i) => {
                let mut res: Option<u8> = None;
                let title = self.ws.docs.get(i).map(|d| d.title()).unwrap_or_default();
                egui::Window::new(t("dlg.conflict_title")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).show(ctx, |ui| {
                    ui.label(tf("dlg.conflict_body", &[("title", title.to_string())]));
                    ui.horizontal(|ui| { if ui.button(t("d.reload")).clicked() { res = Some(0) } if ui.button(t("d.keep")).clicked() { res = Some(1) } });
                });
                match res {
                    Some(0) => { if let Some(d) = self.ws.docs.get_mut(i) { if let Err(e) = d.reload() { d.set_status(e.text()) } } }
                    Some(_) => { if let Some(d) = self.ws.docs.get_mut(i) { d.acknowledge_disk(); d.set_status(t("st.kept")) } }
                    None => keep = Some(Dialog::Conflict(i)),
                }
            }
        }
        if self.dialog.is_none() { self.dialog = keep }
    }
}

fn fmt_n(n: usize) -> String { crate::i18n::int(n as u64) }

fn parse_key(name: &str) -> Option<Key> {
    Some(match name { "up" => Key::ArrowUp, "down" => Key::ArrowDown, "left" => Key::ArrowLeft, "right" => Key::ArrowRight, "enter" => Key::Enter, "escape" => Key::Escape,
        "tab" => Key::Tab, "delete" => Key::Delete, "f2" => Key::F2, "f1" => Key::F1, "pagedown" => Key::PageDown, "z" => Key::Z, "y" => Key::Y, "f" => Key::F, "l" => Key::L, "s" => Key::S, "d" => Key::D, "minus" => Key::Minus,
        "j" => Key::J, "k" => Key::K, "g" => Key::G, "i" => Key::I, "x" => Key::X, "v" => Key::V, "u" => Key::U, _ => return None })
}

/// The window settings every launch shares: title and the 900 x 600 minimum (T54). main.rs adds size, icon and focus.
pub fn base_viewport() -> egui::ViewportBuilder {
    let (w, h) = crate::theme::layout::MIN_WINDOW;
    egui::ViewportBuilder::default().with_title("quoin").with_min_inner_size([w, h])
}

impl eframe::App for App {
    /// Scripted input for tests and screenshots: QUOIN_SCRIPT="down;down;text:abc;enter;key:cmd+z;wait:10;shot:/path.png".
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.force_focus { raw.focused = true }
        if self.script.is_empty() || self.ws.docs.is_empty() { return }
        if self.script_wait > 0 { self.script_wait -= 1; return }
        let Some(step) = self.script.pop_front() else { return };
        let (cmd, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
        match cmd {
            "wait" => self.script_wait = arg.parse().unwrap_or(1),
            "focus" => self.force_focus = true,
            "text" => raw.events.push(egui::Event::Text(arg.to_string())),
            "paste" => raw.events.push(egui::Event::Paste(arg.replace("\\t", "\t").replace("\\n", "\n"))),
            "shot" => { self.shot = Some((arg.to_string(), false)); self.shot_since = Some(std::time::Instant::now()); self.timing.grid_frames.push(0.0) }
            "filter" => { if let Some(d) = self.ws.cur() { self.timing.log(&format!("script: start filter {arg}")); let _ = d.start_filter(arg, None); } }
            "find" => { if let Some(d) = self.ws.cur() { self.timing.log(&format!("script: start find {arg}")); let _ = d.start_find(arg, true); } }
            "sort" => { if let Some(d) = self.ws.cur() { self.timing.log("script: start sort col 2 numeric"); let _ = d.start_sort(arg.parse().unwrap_or(0), SortKind::Numeric, false); } }
            #[cfg(feature = "ai")]
            "aipreview" => { let i = self.ws.active; if let (Some((p, _)), Some(d)) = (self.ai.as_mut(), self.ws.docs.get(i)) { p.demo_preview(d) } }
            #[cfg(feature = "ai")]
            "aisend" => { if let Some((p, _)) = self.ai.as_mut() { p.demo_send() } }
            "scroll" => { let v: Vec<f32> = arg.split(',').filter_map(|s| s.parse().ok()).collect(); if let [x, y, dy] = v[..] {
                raw.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE });
            } }
            "sleep" => { if let Ok(ms) = arg.parse::<u64>() { std::thread::sleep(std::time::Duration::from_millis(ms)); _ctx.request_repaint() } }
            "panel" => { self.registry.open(arg); }
            #[cfg(feature = "sql")]
            "sql" => { self.sql.1 = true; self.sql_script = Some((arg.to_string(), true)) }
            #[cfg(feature = "sql")]
            "sqledit" => { self.sql.1 = true; self.sql_script = Some((arg.to_string(), false)) }
            #[cfg(feature = "ai")]
            "aipanel" => { if let Some((_, open)) = self.ai.as_mut() { *open = true } }
            #[cfg(feature = "control")]
            "agentwrite" => { if let Some(d) = self.ws.cur() { d.agent_write = true } }
            "click" => if let Some((x, y)) = arg.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))) {
                let pos = egui::pos2(x, y);
                raw.events.push(egui::Event::PointerMoved(pos));
                self.script.push_front(format!("release:{x},{y}"));
                self.script.push_front("wait:2".into());
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
            }
            "release" => if let Some((x, y)) = arg.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))) {
                raw.events.push(egui::Event::PointerButton { pos: egui::pos2(x, y), button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
            }
            "waitjob" => { if self.ws.docs.iter().any(|d| d.is_busy() || d.is_indexing()) { self.script.push_front(step.clone()) } }
            "exit" => match crate::script_shot::exit_decision(self.shot.is_some(), self.shot_since.map(|t| t.elapsed()), std::time::Duration::from_secs(15)) {
                crate::script_shot::ExitDecision::Now => { self.timing.report(); std::process::exit(0) }
                crate::script_shot::ExitDecision::Wait => self.script.push_front(step.clone()),
                crate::script_shot::ExitDecision::Fail(m) => { eprintln!("quoin: {m}"); std::process::exit(1) }
            },
            _ => {
                let key = if cmd == "key" { arg } else { cmd };
                let (mods, k) = key.rsplit_once('+').map_or(("", key), |(m, k)| (m, k));
                let m = egui::Modifiers { command: mods.contains("cmd"), ctrl: mods.contains("ctrl"), alt: mods.contains("alt"), shift: mods.contains("shift"), mac_cmd: mods.contains("cmd") };
                if let Some(kk) = parse_key(k) { raw.events.push(egui::Event::Key { key: kk, physical_key: Some(kk), pressed: true, repeat: false, modifiers: m }) }
                else { self.script_shots.push(format!("unknown script key {k}")) }
            }
        }
    }
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        let t_start = Instant::now();
        if let Some(l) = self.timing.last { self.timing.wall.push(t_start.duration_since(l).as_secs_f64() * 1000.0) }
        self.timing.last = Some(t_start);
        self.poll_open(ctx);
        #[cfg(feature = "control")]
        if let Some(h) = self.control.as_mut() {
            h.pump(&mut self.ws.docs); ctx.request_repaint_after(Duration::from_millis(50));
            if self.dialog.is_none() { if let Some(p) = h.pending_open() { self.dialog = Some(Dialog::AgentOpen(p)) } }
            match h.pending_settings().cloned() {
                Some(crate::control_host::SettingsReq::Get) => { let page = self.settings_page(); if let Some(h) = self.control.as_mut() { h.answer_settings(Ok(page)) } }
                Some(r) if self.dialog.is_none() => self.dialog = Some(Dialog::AgentSettings(format!("{r:?}"))),
                _ => {}
            }
        }
        if !self.script.is_empty() { ctx.request_repaint() }
        if std::mem::take(&mut self.cancel_job) { if let Some(d) = self.ws.docs.get_mut(self.ws.active) { d.cancel_job() } }
        let mut working = false;
        for d in self.ws.docs.iter_mut() {
            if d.poll_jobs() { ctx.request_repaint(); if self.timing.on { eprintln!("[timing] {:>8.1} ms  job finished: {} rows in view, status={}", self.timing.t0.elapsed().as_secs_f64() * 1000.0, d.nrows(), d.status()) } }
            if d.poll_index() { ctx.request_repaint(); if self.timing.on && !d.is_indexing() { eprintln!("[timing] {:>8.1} ms  index complete: {} rows, {} errors", self.timing.t0.elapsed().as_secs_f64() * 1000.0, d.nrows(), d.error_count()) } }
            if d.is_busy() || d.is_indexing() { working = true }
        }
        if working { ctx.request_repaint_after(Duration::from_millis(60)) }
        self.sync_watch();
        self.check_disk();
        ctx.request_repaint_after(Duration::from_secs(2));
        // dropped files
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped { self.start_open(ctx, p, OpenOptions::default()) }
        // window close with unsaved changes
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_ok && !self.ws.dirty_titles().is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::ConfirmQuit);
        }
        let kb_busy = ctx.egui_wants_keyboard_input() || self.dialog.is_some();
        // title
        let title = match self.ws.docs.get(self.ws.active) { Some(d) => format!("quoin - {}", d.title()), None => "quoin".into() };
        if title != self.last_title { ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone())); self.last_title = title }
        if self.char_w < 1.0 || self.timing.frames.is_empty() {
            self.char_w = ctx.fonts_mut(|f| f.glyph_width(&egui::FontId::monospace(grid::FONT), 'M'));
        }

        // redesign B+C (ADR 0032): status bar across the window, side bar on the left, then menu, file tabs, banner, file header over the dock
        let pal = self.pal;
        egui::Panel::bottom("status").exact_size(crate::theme::layout::STATUS_H).resizable(false).frame(egui::Frame::new().fill(pal.bg_panel).inner_margin(egui::Margin::symmetric(16, 5)).stroke(egui::Stroke::new(1.0, pal.border_subtle))).show(root, |ui| self.ui_status(ui));
        if ctx.content_rect().width() >= crate::theme::layout::SIDEBAR_FOLD_W { egui::Panel::left("sidebar").exact_size(crate::theme::layout::SIDEBAR_W).resizable(false).frame(egui::Frame::new().fill(pal.bg_panel).inner_margin(egui::Margin { left: 10, right: 10, top: 14, bottom: 8 }).stroke(egui::Stroke::new(1.0, pal.border_subtle))).show(root, |ui| self.ui_sidebar(ui)); }
        egui::Panel::top("menu").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 12, right: 12, top: 4, bottom: 0 })).show(root, |ui| self.ui_menu(ctx, ui));
        // no file: no empty tab row (design review round 2 item 3)
        if !self.ws.docs.is_empty() { egui::Panel::top("tabs").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 0 })).show(root, |ui| self.ui_tabs(ui)); }
        self.ui_banner(root);
        if self.ws.docs.get(self.ws.active).is_some_and(|d| !d.is_sorting()) { egui::Panel::top("file_header").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 14, bottom: 10 })).show(root, |ui| self.ui_file_header(ctx, ui)); }
        if self.bar.is_some() { egui::Panel::top("bar").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 24, right: 24, top: 0, bottom: 8 })).show(root, |ui| self.ui_bar(ctx, ui)); }
        // lazily built panels, then the dock: flags (menu, banner, shortcuts) -> dock tabs, and back when the user closes a tab
        #[cfg(feature = "sql")]
        if self.sql.1 && self.sql.0.is_none() { match crate::sql_panel::SqlPanel::new() { Ok(p) => self.sql.0 = Some(p), Err(e) => { self.sql.1 = false; if let Some(d) = self.ws.cur() { d.set_status(tf("st.sql_err", &[("e", e.to_string())])) } } } }
        #[cfg(feature = "sql")]
        if self.sql_script.is_some() { if let Some(p) = self.sql.0.as_mut() { if let Some((t, r)) = self.sql_script.take() { p.script(t, r) } } }
        let want_errors = self.errors_open && self.ws.docs.get(self.ws.active).is_some_and(|d| !d.is_sorting() && d.error_count() > 0);
        self.dock.sync(&DockTab::Errors, want_errors);
        #[cfg(feature = "sql")]
        self.dock.sync(&DockTab::Sql, self.sql.1);
        #[cfg(feature = "ai")]
        self.dock.sync(&DockTab::Ai, self.ai.as_ref().is_some_and(|(_, o)| *o));
        for id in self.registry.ids() { let want = self.registry.is_open(id); self.dock.sync(&DockTab::Panel(id), want); }
        let mut dock = std::mem::take(&mut self.dock);
        let mut out = GridOut::default();
        // the 24 px left inset frames the grid; with no file the empty state starts flush (design review round 2 item 3)
        let inset = if self.ws.docs.is_empty() { 0 } else { 24 };
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin { left: inset, right: 0, top: 0, bottom: 0 })).show(root, |ui| {
            let mut v = AppViewer { app: self, out: GridOut::default() };
            dock.show(ui, &mut v);
            out = v.out;
        });
        self.errors_open = if want_errors { dock.sync_back(&DockTab::Errors, true) } else { self.errors_open };
        #[cfg(feature = "sql")]
        { self.sql.1 = dock.sync_back(&DockTab::Sql, self.sql.1); }
        #[cfg(feature = "ai")]
        if let Some((_, o)) = self.ai.as_mut() { *o = dock.sync_back(&DockTab::Ai, *o); }
        for id in self.registry.ids() { if self.registry.is_open(id) && !dock.contains(&DockTab::Panel(id)) { self.registry.close(id); } }
        self.dock = dock;
        let active = self.ws.active;
        if let Some((j, desc)) = out.header_menu_sort { if let Some(d) = self.ws.cur() { if let Err(e) = d.start_sort(j, SortKind::Text, desc) { d.set_status(e.text()) } } }
        if let Some(a) = out.cell_menu { self.act(ctx, a) }
        self.handle_input(ctx, kb_busy);
        self.ui_dialog(ctx);

        // the view (frozen, hidden, order, groups) goes to the sidecar once the mouse is up
        if !ctx.input(|i| i.pointer.any_down()) { for d in self.ws.docs.iter_mut() { if d.take_view_dirty() { if let Err(e) = d.persist_view() { d.set_status(format!("sidecar: {e}")) } } } }

        // keyboard focus ring (design review item 5): 2 px accent around the focused control, only after Tab, cleared by a click
        ctx.input(|i| for e in &i.events { match e {
            egui::Event::Key { key: egui::Key::Tab, pressed: true, .. } => self.focus_visible = true,
            egui::Event::PointerButton { pressed: true, .. } => self.focus_visible = false,
            _ => {}
        } });
        if self.focus_visible {
            if let Some(r) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) {
                ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("focus_ring")))
                    .rect_stroke(r.rect.expand(2.0), 4.0, egui::Stroke::new(2.0, pal.accent), egui::StrokeKind::Outside);
            }
        }
        // screenshot hook (QUOIN_SHOT=path.png): saved after the grid has painted a few frames
        if let Some((path, asked)) = self.shot.as_mut() {
            if !*asked && self.timing.grid_frames.len() > 6 { *asked = true; ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(|im| { *SHOT_SLOT.lock().unwrap() = Some(im) }))) }
            let img = SHOT_SLOT.lock().unwrap().take();
            if let Some(img) = img {
                if let Err(m) = crate::script_shot::write_png(path, &img) { eprintln!("quoin: {m}"); std::process::exit(1) }
                self.timing.log("screenshot saved"); self.shot = None;
            }
            ctx.request_repaint();
        }
        // timing
        let cpu = t_start.elapsed().as_secs_f64() * 1000.0;
        if !self.timing.first_done { self.timing.first_done = true; self.timing.log(&format!("first frame built ({cpu:.1} ms of update)")) }
        if self.ws.docs.get(active).is_some() {
            if !self.timing.first_grid { self.timing.first_grid = true; self.timing.log("first grid frame built") }
            self.timing.grid_frames.push(cpu); self.timing.cells = out.frame_cells;
        }
        self.timing.frames.push(cpu);
        if let Some(s) = self.timing.exit_after { if self.timing.t0.elapsed().as_secs_f64() > s { self.timing.report(); std::process::exit(0) } }
    }
}

fn install_fonts(ctx: &egui::Context) { ctx.set_fonts(crate::fonts::definitions(true)) }
