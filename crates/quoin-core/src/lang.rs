//! Interface language: English by default, French as an option (ADR 0031). One process-wide setting, read by the GUI, the CLI and the
//! engine messages. Set from the config (`lang = "en" | "fr"`), the `--lang` flag, the Settings panel or the control server.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Lang { #[default] En, Fr }

static LANG: AtomicU8 = AtomicU8::new(0);

thread_local! { static THREAD: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) }; }

/// The current language: this thread's override if it has one (tests), else the process-wide setting (English until `set_lang` says otherwise).
pub fn lang() -> Lang { THREAD.with(|t| t.get()).unwrap_or_else(|| if LANG.load(Ordering::Relaxed) == 1 { Lang::Fr } else { Lang::En }) }
/// Override the language for the calling thread only, so parallel tests that need French never disturb the others (`None` removes it).
pub fn set_thread_lang(l: Option<Lang>) { THREAD.with(|t| t.set(l)) }
pub fn set_lang(l: Lang) { LANG.store(if l == Lang::Fr { 1 } else { 0 }, Ordering::Relaxed) }

impl Lang {
    pub fn parse(s: &str) -> Option<Lang> { match s.trim().to_ascii_lowercase().as_str() { "en" => Some(Lang::En), "fr" => Some(Lang::Fr), _ => None } }
    pub fn code(self) -> &'static str { match self { Lang::En => "en", Lang::Fr => "fr" } }
    /// A count with the group separator of the language: `142,460,000` in English, `142 460 000` (narrow no-break spaces, U+202F) in French.
    pub fn int(self, n: u64) -> String {
        let sep = if self == Lang::Fr { '\u{202f}' } else { ',' };
        let s = n.to_string();
        let mut o = String::with_capacity(s.len() + s.len() / 3);
        for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(sep) } o.push(c) }
        o
    }
}
/// A count in the current language.
pub fn fmt_int(n: u64) -> String { lang().int(n) }
