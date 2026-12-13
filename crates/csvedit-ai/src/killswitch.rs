use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// Global "stop all AI traffic" flag. Cheap to clone; clones share the flag.
#[derive(Debug, Clone, Default)]
pub struct KillSwitch(Arc<AtomicBool>);

static GLOBAL: OnceLock<KillSwitch> = OnceLock::new();

impl KillSwitch {
    pub fn new() -> Self {
        Self::default()
    }
    /// The process-wide switch (what the UI toggles).
    pub fn global() -> Self {
        GLOBAL.get_or_init(KillSwitch::new).clone()
    }
    pub fn engage(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn release(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
    pub fn is_engaged(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
