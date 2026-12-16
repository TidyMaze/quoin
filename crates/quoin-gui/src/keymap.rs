//! Keymap (TOML-configurable), independent of the rendering library.
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

macro_rules! actions {
    ($($v:ident = $n:literal, $l:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Action { None, $($v),* }
        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$v),*];
            pub fn name(self) -> &'static str { match self { Action::None => "none", $(Action::$v => $n),* } }
            /// English label (the id of the French text, see `label`).
            pub fn label_en(self) -> &'static str { match self { Action::None => "None", $(Action::$v => $l),* } }
            /// Label shown to the user: in the current language (French text of `panels::i18n_panels::action_fr`; English is the default and the fallback).
            pub fn label(self) -> &'static str { if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { crate::panels::i18n_panels::action_fr(self.name()).unwrap_or_else(|| self.label_en()) } else { self.label_en() } }
            pub fn from_name(s: &str) -> Option<Action> { match s { "none" => Some(Action::None), $($n => Some(Action::$v),)* _ => None } }
        }
    };
}
actions! {
    MoveUp = "move_up", "Move up"; MoveDown = "move_down", "Move down"; MoveLeft = "move_left", "Move left"; MoveRight = "move_right", "Move right";
    ExtendUp = "extend_up", "Extend selection up"; ExtendDown = "extend_down", "Extend selection down";
    ExtendLeft = "extend_left", "Extend selection left"; ExtendRight = "extend_right", "Extend selection right";
    PageUp = "page_up", "Page up"; PageDown = "page_down", "Page down";
    RowStart = "row_start", "Row start"; RowEnd = "row_end", "Row end"; FirstRow = "first_row", "First row"; LastRow = "last_row", "Last row";
    Edit = "edit", "Edit cell"; Escape = "escape", "Cancel / close"; Delete = "delete", "Clear cells";
    Copy = "copy", "Copy"; Cut = "cut", "Cut"; Paste = "paste", "Paste"; SelectAll = "select_all", "Select all";
    Undo = "undo", "Undo"; Redo = "redo", "Redo";
    Save = "save", "Save"; SaveAs = "save_as", "Save as"; Open = "open", "Open file"; CloseTab = "close_tab", "Close tab";
    NextTab = "next_tab", "Next tab"; PrevTab = "prev_tab", "Previous tab";
    Find = "find", "Find"; FindNext = "find_next", "Find next"; FindPrev = "find_prev", "Find previous";
    Filter = "filter", "Filter rows (regex)"; ClearFilter = "clear_filter", "Clear filter";
    InsertRowBelow = "insert_row_below", "Insert row below"; InsertRowAbove = "insert_row_above", "Insert row above";
    DeleteRow = "delete_row", "Delete row(s)"; DuplicateRow = "duplicate_row", "Duplicate row";
    MoveRowUp = "move_row_up", "Move row up"; MoveRowDown = "move_row_down", "Move row down";
    InsertColRight = "insert_col_right", "Insert column right"; DeleteCol = "delete_col", "Delete column"; DuplicateCol = "duplicate_col", "Duplicate column";
    SortAsc = "sort_asc", "Sort column ascending"; SortDesc = "sort_desc", "Sort column descending";
    ToggleTheme = "toggle_theme", "Toggle light/dark"; ToggleErrors = "toggle_errors", "Show/hide error panel"; Help = "help", "Help";
    PanelReplace = "panel_replace", "Find and replace panel"; PanelExport = "panel_export", "Export panel"; PanelSettings = "panel_settings", "Settings panel";
    PanelTypes = "panel_types", "Types and unique key panel"; PanelStats = "panel_stats", "Statistics panel"; PanelGroupBy = "panel_groupby", "Group by / pivot panel"; PanelDiff = "panel_diff", "Compare two files panel";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme { Dark, Light }

/// Where a key is pressed (ADR 0026). A binding lives in one context; the most specific context that has the key wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Context { Global, Grid, CellEditor, SqlEditor, Panel, Dialog }
impl Context {
    pub const ALL: [Context; 6] = [Context::Global, Context::Grid, Context::CellEditor, Context::SqlEditor, Context::Panel, Context::Dialog];
    pub fn name(self) -> &'static str {
        match self { Context::Global => "global", Context::Grid => "grid", Context::CellEditor => "cell_editor", Context::SqlEditor => "sql_editor", Context::Panel => "panel", Context::Dialog => "dialog" }
    }
    /// Label for the settings panel, in the current language.
    pub fn label(self) -> &'static str {
        if quoin_core::lang::lang() == quoin_core::lang::Lang::En { return match self { Context::Global => "Global", Context::Grid => "Grid", Context::CellEditor => "Cell editor", Context::SqlEditor => "SQL editor", Context::Panel => "Panel", Context::Dialog => "Dialog" } }
        match self { Context::Global => "Global", Context::Grid => "Grille", Context::CellEditor => "Édition de cellule", Context::SqlEditor => "Éditeur SQL", Context::Panel => "Panneau", Context::Dialog => "Dialogue" }
    }
    pub fn from_name(s: &str) -> Option<Context> { Context::ALL.into_iter().find(|c| c.name() == s) }
    /// From the most specific context to `Global`: the order in which a key is looked up. The cell editor sits on top of the grid.
    pub fn chain(self) -> &'static [Context] {
        match self {
            Context::Global => &[Context::Global],
            Context::Grid => &[Context::Grid, Context::Global],
            Context::CellEditor => &[Context::CellEditor, Context::Grid, Context::Global],
            Context::SqlEditor => &[Context::SqlEditor, Context::Global],
            Context::Panel => &[Context::Panel, Context::Global],
            Context::Dialog => &[Context::Dialog, Context::Global],
        }
    }
}

#[derive(Clone, Debug)]
pub struct KeyEv { pub key: String, pub mods: Mods }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods { pub cmd: bool, pub ctrl: bool, pub alt: bool, pub shift: bool }
impl KeyEv {
    pub fn new(key: &str, mods: &str) -> KeyEv {
        let mut m = Mods::default();
        for p in mods.split('+').filter(|p| !p.is_empty()) {
            match p { "mod" | "cmd" => m.cmd = true, "ctrl" => m.ctrl = true, "alt" => m.alt = true, "shift" => m.shift = true, _ => {} }
        }
        KeyEv { key: key.to_lowercase(), mods: m }
    }
    pub fn canon(&self) -> String { canon(self.mods, &self.key) }
}
fn canon(m: Mods, key: &str) -> String {
    let mut s = String::new();
    if m.cmd { s.push_str("mod+") }
    if m.ctrl { s.push_str("ctrl+") }
    if m.alt { s.push_str("alt+") }
    if m.shift { s.push_str("shift+") }
    s.push_str(key);
    s
}
fn canon_str(spec: &str) -> String {
    let parts: Vec<&str> = spec.split('+').collect();
    let (key, mods) = parts.split_last().map(|(k, m)| (*k, m.join("+"))).unwrap_or(("", String::new()));
    KeyEv::new(key, &mods).canon()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config { pub theme: Theme, /// Bindings of the `global` context (the flat `[keys]` table of old configs).
    pub keys: BTreeMap<String, String>, /// Bindings of the other contexts (`[keys.grid]`, `[keys.cell_editor]`, ...); never holds `Global`.
    pub contexts: BTreeMap<Context, BTreeMap<String, String>>, /// Optional AI panel (feature `ai` only). Off unless the user writes `ai = true`.
    pub ai: bool,
    /// Attached mode (feature `control`): a private socket for an agent. Off unless the user writes `control = true`.
    pub control: bool,
    /// Interface language (`lang = "en" | "fr"`, ADR 0031). English unless the config, `--lang` or the Settings panel says French.
    pub lang: quoin_core::lang::Lang }
impl Default for Config { fn default() -> Self { Config { lang: quoin_core::lang::Lang::En, theme: Theme::Dark, keys: BTreeMap::new(), contexts: BTreeMap::new(), ai: false, control: false } } }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw { theme: Option<String>, /// ADR 0029: Vim keys were removed; an old `vim = ...` is accepted and ignored.
    #[allow(dead_code)] vim: Option<toml::Value>, keys: Option<BTreeMap<String, toml::Value>>, ai: Option<bool>, control: Option<bool>, lang: Option<String> }
impl Config {
    pub fn from_toml(s: &str) -> Result<Config, String> {
        let raw: Raw = toml::from_str(s).map_err(|e| format!("config: {e}"))?;
        let theme = match raw.theme.as_deref() { None | Some("dark") => Theme::Dark, Some("light") => Theme::Light, Some(o) => return Err(format!("config: unknown theme {o:?} (dark|light)")) };
        let lang = match raw.lang.as_deref() { None => quoin_core::lang::Lang::En, Some(l) => quoin_core::lang::Lang::parse(l).ok_or_else(|| format!("config: unknown lang {l:?} (en|fr)"))? };
        let (mut keys, mut contexts) = (BTreeMap::new(), BTreeMap::new());
        for (k, v) in raw.keys.unwrap_or_default() {
            match v {
                toml::Value::String(a) => { if Action::from_name(&a).is_none() { return Err(format!("config: unknown action {a:?} for key {k:?}")) } keys.insert(k, a); }
                toml::Value::Table(t) => {
                    let ctx = match Context::from_name(&k) { Some(c) if c != Context::Global => c, _ => return Err(format!("config: unknown key context {k:?} (grid|cell_editor|sql_editor|panel|dialog; global bindings go directly under [keys])")) };
                    let m: &mut BTreeMap<String, String> = contexts.entry(ctx).or_default();
                    for (key, a) in t {
                        let toml::Value::String(a) = a else { return Err(format!("config: key {key:?} in [keys.{k}] must be an action name")) };
                        if Action::from_name(&a).is_none() { return Err(format!("config: unknown action {a:?} for key {key:?}")) }
                        m.insert(key, a);
                    }
                }
                _ => return Err(format!("config: [keys] {k:?} must be an action name or a context table")),
            }
        }
        Ok(Config { lang, theme, keys, contexts, ai: raw.ai.unwrap_or(false), control: raw.control.unwrap_or(false) })
    }
    /// The bindings written for one context (`Global` is `keys`).
    pub fn context_keys(&self, c: Context) -> BTreeMap<String, String> {
        if c == Context::Global { self.keys.clone() } else { self.contexts.get(&c).cloned().unwrap_or_default() }
    }
    /// The config file text (read back by `from_toml`).
    pub fn to_toml(&self) -> String {
        #[derive(serde::Serialize)]
        #[serde(untagged)]
        enum V<'a> { A(&'a str), T(&'a BTreeMap<String, String>) }
        #[derive(serde::Serialize)]
        struct Out<'a> { theme: &'a str, lang: &'a str, ai: bool, control: bool, keys: BTreeMap<&'a str, V<'a>> }
        // plain strings first, then one sub-table per context (toml needs values before tables; the BTreeMap order of names would not do it)
        let mut keys: BTreeMap<&str, V> = BTreeMap::new();
        for (k, a) in &self.keys { keys.insert(k.as_str(), V::A(a.as_str())); }
        for (c, m) in &self.contexts { if !m.is_empty() { keys.insert(c.name(), V::T(m)); } }
        let o = Out { lang: self.lang.code(), theme: if self.theme == Theme::Light { "light" } else { "dark" }, ai: self.ai, control: self.control, keys };
        toml::to_string(&o).unwrap_or_default()
    }
    /// Write the user config atomically (temp file + rename).
    pub fn save(&self) -> std::io::Result<()> {
        let p = Config::path().ok_or_else(|| std::io::Error::other("no HOME"))?;
        if let Some(d) = p.parent() { std::fs::create_dir_all(d)? }
        let tmp = p.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())?;
        std::fs::rename(&tmp, &p)
    }
    pub fn path() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(std::path::Path::new(&home).join(".config/quoin/config.toml"))
    }
    /// Load the user config; a missing file is the default, a bad one is an error message plus the default.
    pub fn load() -> (Config, Option<String>) {
        match std::env::var_os("HOME") { Some(h) => Config::load_from(std::path::Path::new(&h)), None => (Config::default(), None) }
    }
    /// Same as `load` for a given home. `~/.config/quoin/config.toml` wins; when it is absent the pre-rename `~/.config/csvedit/config.toml` is read (never written).
    pub fn load_from(home: &std::path::Path) -> (Config, Option<String>) {
        let new = home.join(".config/quoin/config.toml");
        let (p, text) = match std::fs::read_to_string(&new) {
            Ok(t) => (new, t),
            Err(_) => { let old = home.join(".config/csvedit/config.toml"); match std::fs::read_to_string(&old) { Ok(t) => (old, t), Err(_) => return (Config::default(), None) } }
        };
        match Config::from_toml(&text) { Ok(c) => (c, None), Err(e) => (Config::default(), Some(format!("{}: {e}", p.display()))) }
    }
}

pub const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("up", "move_up"), ("down", "move_down"), ("left", "move_left"), ("right", "move_right"),
    ("shift+up", "extend_up"), ("shift+down", "extend_down"), ("shift+left", "extend_left"), ("shift+right", "extend_right"),
    ("pageup", "page_up"), ("pagedown", "page_down"), ("home", "row_start"), ("end", "row_end"),
    ("mod+up", "first_row"), ("mod+down", "last_row"), ("mod+left", "row_start"), ("mod+right", "row_end"),
    ("f2", "edit"), ("enter", "edit"), ("escape", "escape"), ("delete", "delete"), ("backspace", "delete"),
    ("mod+c", "copy"), ("mod+x", "cut"), ("mod+v", "paste"), ("mod+a", "select_all"),
    ("mod+z", "undo"), ("mod+shift+z", "redo"), ("mod+y", "redo"),
    ("mod+s", "save"), ("mod+shift+s", "save_as"), ("mod+o", "open"), ("mod+w", "close_tab"),
    ("mod+alt+right", "next_tab"), ("mod+alt+left", "prev_tab"), ("ctrl+tab", "next_tab"), ("ctrl+shift+tab", "prev_tab"),
    ("mod+f", "find"), ("mod+g", "find_next"), ("mod+shift+g", "find_prev"),
    ("mod+l", "filter"), ("mod+shift+l", "clear_filter"),
    ("mod+enter", "insert_row_below"), ("mod+shift+enter", "insert_row_above"), ("mod+minus", "delete_row"), ("mod+d", "duplicate_row"),
    ("mod+alt+up", "move_row_up"), ("mod+alt+down", "move_row_down"),
    ("mod+shift+equals", "insert_col_right"), ("mod+shift+minus", "delete_col"), ("mod+shift+d", "duplicate_col"),
    ("mod+shift+t", "toggle_theme"), ("mod+e", "toggle_errors"), ("f1", "help"), ("mod+h", "panel_replace"), ("mod+shift+e", "panel_export"), ("mod+,", "panel_settings"),
    ("mod+shift+i", "panel_types"), ("mod+i", "panel_stats"), ("mod+shift+p", "panel_groupby"), ("mod+shift+m", "panel_diff"),
];

pub struct Resolver {
    cfg: Config,
    /// One map per context: a key maps to an action, or to `Action::None` (an explicit mask of what a less specific context binds).
    maps: HashMap<Context, HashMap<String, Action>>,
}
impl Resolver {
    pub fn new(cfg: Config) -> Resolver {
        let mut maps: HashMap<Context, HashMap<String, Action>> = HashMap::new();
        let g = maps.entry(Context::Global).or_default();
        for (k, a) in DEFAULT_KEYS { g.insert(canon_str(k), Action::from_name(a).unwrap()); }
        // global: `none` removes the default (as before)
        for (k, a) in &cfg.keys { let act = Action::from_name(a).unwrap_or(Action::None); if act == Action::None { g.remove(&canon_str(k)); } else { g.insert(canon_str(k), act); } }
        // other contexts: `none` is kept as a mask so the lookup stops there
        for (c, m) in &cfg.contexts { let t = maps.entry(*c).or_default(); for (k, a) in m { t.insert(canon_str(k), Action::from_name(a).unwrap_or(Action::None)); } }
        Resolver { cfg, maps }
    }
    pub fn config(&self) -> &Config { &self.cfg }
    /// Replace the whole config (theme, key bindings): the key map is rebuilt.
    pub fn replace_config(&mut self, cfg: Config) { *self = Resolver::new(cfg) }
    pub fn set_theme(&mut self, t: Theme) { self.cfg.theme = t }
    /// The action of `ev` as the grid sees it (grid, then global): the behaviour before contexts existed.
    pub fn resolve(&mut self, ev: &KeyEv) -> Option<Action> { self.resolve_in(ev, Context::Grid) }
    /// The action of `ev` where it was pressed: the most specific context of `ctx.chain()` that binds the key wins; `none` there masks the rest.
    pub fn resolve_in(&self, ev: &KeyEv, ctx: Context) -> Option<Action> {
        let key = ev.canon();
        for c in ctx.chain() {
            if let Some(a) = self.maps.get(c).and_then(|m| m.get(&key)) { return if *a == Action::None { None } else { Some(*a) } }
        }
        None
    }
    /// Like `resolve_in` but ignoring `Global`: used while a text widget (cell editor, SQL editor, panel field) has the keyboard, where the default
    /// bindings (Enter, arrows, Cmd+keys) must not fire and only what the user set for that context (or inherited from `Grid`) applies.
    pub fn resolve_specific(&self, ev: &KeyEv, ctx: Context) -> Option<Action> {
        let key = ev.canon();
        for c in ctx.chain().iter().filter(|c| **c != Context::Global) {
            if let Some(a) = self.maps.get(c).and_then(|m| m.get(&key)) { return if *a == Action::None { None } else { Some(*a) } }
        }
        None
    }
    /// What `ev` is bound to in exactly this context (no inheritance): a clash exists only when this is `Some`.
    pub fn binding_in(&self, ev: &KeyEv, ctx: Context) -> Option<Action> {
        self.maps.get(&ctx).and_then(|m| m.get(&ev.canon())).copied().filter(|a| *a != Action::None)
    }
    pub fn help_lines(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.maps.get(&Context::Global).into_iter().flat_map(|m| m.iter()).map(|(k, a)| (k.clone(), a.label().to_string())).collect();
        v.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        v
    }
}
