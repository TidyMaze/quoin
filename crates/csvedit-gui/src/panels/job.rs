//! A cancellable worker thread with a progress cell: the UI polls `try_take`, never waits.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// Progress shared with the worker: `done / total` (total 0 = unknown).
#[derive(Default)]
pub struct Progress { done: AtomicU64, total: AtomicU64 }
impl Progress {
    pub fn set(&self, done: u64, total: u64) { self.done.store(done, Ordering::Relaxed); self.total.store(total, Ordering::Relaxed) }
    pub fn pct(&self) -> f32 { let t = self.total.load(Ordering::Relaxed); if t == 0 { 0.0 } else { (self.done.load(Ordering::Relaxed) as f32 / t as f32).min(1.0) } }
}

pub struct Job<T> { cancel: Arc<AtomicBool>, progress: Arc<Progress>, rx: Receiver<T>, finished: bool }
impl<T: Send + 'static> Job<T> {
    pub fn spawn(f: impl FnOnce(&AtomicBool, &Progress) -> T + Send + 'static) -> Job<T> {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let (c, p) = (cancel.clone(), progress.clone());
        std::thread::spawn(move || { let r = f(&c, &p); let _ = tx.send(r); });
        Job { cancel, progress, rx, finished: false }
    }
    pub fn cancel(&self) { self.cancel.store(true, Ordering::Relaxed) }
    pub fn pct(&self) -> f32 { self.progress.pct() }
    /// The result once, when the worker is done (never blocks).
    pub fn try_take(&mut self) -> Option<T> {
        if self.finished { return None }
        match self.rx.try_recv() { Ok(v) => { self.finished = true; Some(v) } Err(TryRecvError::Empty) => None, Err(TryRecvError::Disconnected) => { self.finished = true; None } }
    }
    pub fn is_running(&self) -> bool { !self.finished }
    /// Block until done (tests, headless callers).
    pub fn wait(mut self) -> Option<T> { if self.finished { return None } self.finished = true; self.rx.recv().ok() }
}

/// Shown by Replace, Compare and Group-by while the file is still being indexed: results cover only the rows indexed so far.
pub fn indexing_note(indexing: bool, pct: f32) -> Option<String> {
    indexing.then(|| format!("Indexation en cours : {:.0} %. Les résultats ne portent que sur les lignes déjà indexées.", (pct * 100.0).floor()))
}
/// Actions that write or must be exact wait for the index to finish.
pub fn indexing_block_reason(indexing: bool) -> Option<String> {
    indexing.then(|| "Attendez la fin de l'indexation : l'action ne porterait que sur une partie du fichier.".to_string())
}
pub fn index_pct(doc: &crate::model::Doc) -> f32 { let ip = doc.index_progress(); if ip.bytes_total > 0 { ip.bytes_done as f32 / ip.bytes_total as f32 } else { 0.0 } }
