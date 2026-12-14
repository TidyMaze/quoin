//! Status-bar text for the Parquet copy of a big file (T29, ADR 0030).
use csvedit_query::cache::CacheEvent;

/// What to write in the status bar: progress while converting, else why there is no copy. `None` = nothing to say.
pub fn cache_status(progress: Option<(u64, u64)>, last: Option<CacheEvent>) -> Option<String> {
    if let Some((done, total)) = progress {
        let pct = if total == 0 { 0 } else { (done.saturating_mul(100) / total).min(99) };
        return Some(format!("Préparation de la copie rapide… {pct} %"));
    }
    match last? {
        CacheEvent::RefusedSpace { need, free } => Some(format!("Pas assez d'espace disque pour la copie rapide ({} Mo nécessaires, {} Mo libres) : le CSV est lu directement, plus lentement", need >> 20, free >> 20)),
        CacheEvent::Failed(e) => Some(format!("Copie rapide impossible ({e}) : le CSV est lu directement, plus lentement")),
        CacheEvent::Hit | CacheEvent::Converted { .. } => None,
    }
}
