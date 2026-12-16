//! Status-bar text for the Parquet copy of a big file (T29, ADR 0030).
use quoin_query::cache::CacheEvent;

/// What to write in the status bar: progress while converting, else why there is no copy. `None` = nothing to say.
pub fn cache_status(progress: Option<(u64, u64)>, last: Option<CacheEvent>) -> Option<String> {
    if let Some((done, total)) = progress {
        let pct = if total == 0 { 0 } else { (done.saturating_mul(100) / total).min(99) };
        return Some(crate::i18n::tf("cache.preparing", &[("pct", pct.to_string())]));
    }
    match last? {
        CacheEvent::RefusedSpace { need, free } => Some(crate::i18n::tf("cache.nospace", &[("need", (need >> 20).to_string()), ("free", (free >> 20).to_string())])),
        CacheEvent::Failed(e) => Some(crate::i18n::tf("cache.failed", &[("e", e.to_string())])),
        CacheEvent::Hit | CacheEvent::Converted { .. } => None,
    }
}
