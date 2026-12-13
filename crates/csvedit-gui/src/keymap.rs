//! Keymap (TOML-configurable) and vim mode, independent of the rendering library.
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

macro_rules! actions {
    ($($v:ident = $n:literal, $l:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Action { None, $($v),* }
        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$v),*];
            pub fn name(self) -> &'static str { match self { Action::None => "none", $(Action::$v => $n),* } }
            pub fn label(self) -> &'static str { match self { Action::None => "None", $(Action::$v => $l),* } }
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimMode { Normal, Insert, Visual }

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
pub struct Config { pub theme: Theme, pub vim: bool, pub keys: BTreeMap<String, String>, /// Optional AI panel (feature `ai` only). Off unless the user writes `ai = true`.
    pub ai: bool,
    /// Attached mode (feature `control`): a private socket for an agent. Off unless the user writes `control = true`.
    pub control: bool }
impl Default for Config { fn default() -> Self { Config { theme: Theme::Dark, vim: false, keys: BTreeMap::new(), ai: false, control: false } } }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw { theme: Option<String>, vim: Option<bool>, keys: Option<BTreeMap<String, String>>, ai: Option<bool>, control: Option<bool> }
impl Config {
    pub fn from_toml(s: &str) -> Result<Config, String> {
        let raw: Raw = toml::from_str(s).map_err(|e| format!("config: {e}"))?;
        let theme = match raw.theme.as_deref() { None | Some("dark") => Theme::Dark, Some("light") => Theme::Light, Some(o) => return Err(format!("config: unknown theme {o:?} (dark|light)")) };
        let keys = raw.keys.unwrap_or_default();
        for (k, a) in &keys { if Action::from_name(a).is_none() { return Err(format!("config: unknown action {a:?} for key {k:?}")) } }
        Ok(Config { theme, vim: raw.vim.unwrap_or(false), keys, ai: raw.ai.unwrap_or(false), control: raw.control.unwrap_or(false) })
    }
    /// The config file text (read back by `from_toml`).
    pub fn to_toml(&self) -> String {
        #[derive(serde::Serialize)]
        struct Out<'a> { theme: &'a str, vim: bool, ai: bool, control: bool, keys: &'a BTreeMap<String, String> }
        let o = Out { theme: if self.theme == Theme::Light { "light" } else { "dark" }, vim: self.vim, ai: self.ai, control: self.control, keys: &self.keys };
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
        Some(std::path::Path::new(&home).join(".config/csvedit/config.toml"))
    }
    /// Load the user config; a missing file is the default, a bad one is an error message plus the default.
    pub fn load() -> (Config, Option<String>) {
        let Some(p) = Config::path() else { return (Config::default(), None) };
        match std::fs::read_to_string(&p) {
            Ok(s) => match Config::from_toml(&s) { Ok(c) => (c, None), Err(e) => (Config::default(), Some(format!("{}: {e}", p.display()))) },
            Err(_) => (Config::default(), None),
        }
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
const VIM_KEYS: &[(&str, &str)] = &[
    ("h", "move_left"), ("j", "move_down"), ("k", "move_up"), ("l", "move_right"),
    ("shift+g", "last_row"), ("0", "row_start"), ("ctrl+d", "page_down"), ("ctrl+u", "page_up"),
    ("x", "delete"), ("p", "paste"), ("u", "undo"), ("ctrl+r", "redo"),
    ("slash", "find"), ("n", "find_next"), ("shift+n", "find_prev"),
    ("i", "edit"), ("a", "edit"), ("o", "insert_row_below"), ("shift+o", "insert_row_above"), ("shift+d", "delete_row"),
];
const VIM_SEQ: &[(&str, &str)] = &[("gg", "first_row"), ("dd", "delete_row"), ("yy", "copy")];
const VIM_VISUAL: &[(&str, &str)] = &[("h", "extend_left"), ("j", "extend_down"), ("k", "extend_up"), ("l", "extend_right"), ("y", "copy"), ("d", "cut"), ("x", "cut")];

pub struct Resolver {
    cfg: Config,
    map: HashMap<String, Action>,
    mode: VimMode,
    pending: Option<String>,
}
impl Resolver {
    pub fn new(cfg: Config) -> Resolver {
        let mut map = HashMap::new();
        for (k, a) in DEFAULT_KEYS { map.insert(canon_str(k), Action::from_name(a).unwrap()); }
        for (k, a) in &cfg.keys { let act = Action::from_name(a).unwrap_or(Action::None); if act == Action::None { map.remove(&canon_str(k)); } else { map.insert(canon_str(k), act); } }
        Resolver { cfg, map, mode: VimMode::Normal, pending: None }
    }
    pub fn config(&self) -> &Config { &self.cfg }
    /// Replace the whole config (theme, vim, key bindings): the key map is rebuilt.
    pub fn replace_config(&mut self, cfg: Config) { *self = Resolver::new(cfg) }
    pub fn set_theme(&mut self, t: Theme) { self.cfg.theme = t }
    pub fn vim_mode(&self) -> VimMode { self.mode }
    pub fn vim_enabled(&self) -> bool { self.cfg.vim }
    pub fn set_vim(&mut self, on: bool) { self.cfg.vim = on; self.mode = VimMode::Normal; self.pending = None }
    pub fn end_insert(&mut self) { if self.mode == VimMode::Insert { self.mode = VimMode::Normal } }
    fn vim_lookup(table: &[(&str, &str)], canon: &str) -> Option<Action> {
        table.iter().find(|(k, _)| canon_str(k) == canon).and_then(|(_, a)| Action::from_name(a))
    }
    pub fn resolve(&mut self, ev: &KeyEv) -> Option<Action> {
        let c = ev.canon();
        if !self.cfg.vim { return self.map.get(&c).copied() }
        match self.mode {
            VimMode::Insert => {
                if c == "escape" { self.mode = VimMode::Normal; return Some(Action::Escape) }
                return self.map.get(&c).copied().filter(|a| matches!(a, Action::Save | Action::Undo | Action::Redo));
            }
            VimMode::Visual => {
                self.pending = None;
                if c == "escape" { self.mode = VimMode::Normal; return Some(Action::Escape) }
                if let Some(a) = Self::vim_lookup(VIM_VISUAL, &c) { self.mode = VimMode::Normal; if !matches!(a, Action::ExtendLeft | Action::ExtendDown | Action::ExtendUp | Action::ExtendRight) { return Some(a) } self.mode = VimMode::Visual; return Some(a) }
            }
            VimMode::Normal => {}
        }
        // Normal mode: sequences first.
        if let Some(p) = self.pending.take() {
            let seq = format!("{p}{}", ev.key);
            if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.shift && let Some(a) = VIM_SEQ.iter().find(|(k, _)| *k == seq).and_then(|(_, a)| Action::from_name(a)) { return Some(a) }
        }
        if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift && VIM_SEQ.iter().any(|(k, _)| k.starts_with(ev.key.as_str()) && k.len() == 2) {
            self.pending = Some(ev.key.clone());
            return None;
        }
        if c == "v" { self.mode = VimMode::Visual; return Some(Action::None) }
        if c == "escape" { return Some(Action::Escape) }
        if let Some(a) = Self::vim_lookup(VIM_KEYS, &c) {
            if matches!(a, Action::Edit | Action::InsertRowBelow | Action::InsertRowAbove) { self.mode = VimMode::Insert; if a != Action::Edit { return Some(a) } }
            return Some(a);
        }
        self.map.get(&c).copied()
    }
    pub fn help_lines(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.map.iter().map(|(k, a)| (k.clone(), a.label().to_string())).collect();
        v.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        v
    }
}
