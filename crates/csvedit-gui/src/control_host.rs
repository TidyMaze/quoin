//! Attached mode (feature `control`, design/control.md section 1): the GUI side of the control protocol.
//! A private Unix socket (0600, per-launch token) lets an agent read the open tabs and, only when the user switched
//! "Autoriser l'agent à modifier" on for that tab, edit them. Agent edits go through the SAME `Table` (same `Arc`) and the same undo
//! history as the user's; `ApplyEdits` / `Repair` are one undo step (core `Table::group`).
//!
//! Threading: the socket threads only forward commands over a channel; `pump` (called every UI frame, on the UI thread) runs them
//! on a `CoreController` that shares the documents' tables. The UI never holds a table read guard across `pump`.
use crate::model::Doc;
use csvedit_control::protocol::{Command, ControlError, Reply};
use csvedit_control::transport::ControlServer;
use csvedit_control::{Controller, CoreController};
use csvedit_control::policy::PathPolicy;
use csvedit_core::Table;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

type Reqs = (Command, Sender<Result<Reply, ControlError>>);

#[derive(Default)]
struct Shared { connected: bool, client: Option<String> }

/// What the socket threads see: forwards one command at a time to the UI thread and waits for the answer.
struct Adapter { tx: Sender<Reqs>, shared: Arc<Mutex<Shared>> }
impl Controller for Adapter {
    fn execute(&mut self, cmd: Command) -> Result<Reply, ControlError> {
        let (rtx, rrx) = channel();
        self.tx.send((cmd, rtx)).map_err(|_| ControlError::Io { message: "csvedit is closing".into() })?;
        rrx.recv_timeout(Duration::from_secs(60)).map_err(|_| ControlError::Io { message: "csvedit did not answer in time (the window may be busy)".into() })?
    }
    fn on_agent_connected(&mut self, client: &str) { let mut s = self.shared.lock().unwrap(); s.connected = true; s.client = Some(client.into()) }
    fn on_agent_disconnected(&mut self) { let mut s = self.shared.lock().unwrap(); s.connected = false; s.client = None }
}

/// An app-settings request the UI thread must answer (the GUI owns theme and key bindings).
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsReq { Get, Set { theme: Option<String>, keys: Option<std::collections::BTreeMap<String, String>> } }

struct OpenAsk { path: PathBuf, cmd: Command, reply: Sender<Result<Reply, ControlError>> }

struct Attached { table: Arc<RwLock<Table>>, tab: String, seen_version: u64, write: bool }

pub struct ControlHost {
    core: Arc<Mutex<CoreController>>,
    rx: Receiver<Reqs>,
    shared: Arc<Mutex<Shared>>,
    attached: Vec<Attached>,
    server: ControlServer,
    ask: Option<OpenAsk>,
    settings: Option<(SettingsReq, Sender<Result<Reply, ControlError>>)>,
    running: Option<Running>,
    heavy_delay: Duration,
}

/// A heavy (read-only, potentially long) command executing on a worker thread.
struct Running { name: &'static str, done: Receiver<()>, reply: Sender<Result<Reply, ControlError>>, abandoned: Arc<AtomicBool> }

/// Commands that may scan a whole file. They never mutate the table, so they run on a worker while the UI keeps painting; user edits are refused meanwhile.
fn is_heavy(c: &Command) -> bool {
    matches!(c, Command::Find { .. } | Command::Filter { .. } | Command::Sort { .. } | Command::ColumnStats { .. } | Command::SqlQuery { .. } | Command::DiffFiles { .. } | Command::Validate { .. } | Command::Export { .. } | Command::ProposeEdits { .. })
}

impl ControlHost {
    /// Start in the default runtime dir (`$TMPDIR/csvedit-<uid>`).
    pub fn start() -> std::io::Result<ControlHost> { Self::start_in(&csvedit_control::transport::runtime_dir()) }
    pub fn start_in(dir: &Path) -> std::io::Result<ControlHost> {
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let adapter: Arc<Mutex<dyn Controller>> = Arc::new(Mutex::new(Adapter { tx, shared: shared.clone() }));
        let server = ControlServer::start_in(dir, adapter)?;
        Ok(ControlHost { core: Arc::new(Mutex::new(CoreController::new(PathPolicy::new(), false))), rx, shared, attached: vec![], server, ask: None, settings: None, running: None, heavy_delay: Duration::ZERO })
    }
    pub fn socket(&self) -> &Path { &self.server.socket }
    pub fn token_file(&self) -> &Path { &self.server.token_file }
    /// For the "Agent connecté" badge.
    pub fn agent_connected(&self) -> bool { self.shared.lock().unwrap().connected }
    pub fn agent_name(&self) -> Option<String> { self.shared.lock().unwrap().client.clone() }

    /// A file an agent asked to open that is not open yet: the UI must ask the user (Autoriser / Refuser), then call `complete_open`.
    pub fn pending_open(&self) -> Option<PathBuf> { self.ask.as_ref().map(|a| a.path.clone()) }
    /// The user's answer. On `allow` the UI has ALREADY opened the file as an ordinary tab (it is in `docs`); the agent gets that tab.
    pub fn complete_open(&mut self, allow: bool, docs: &mut [Doc]) {
        let Some(a) = self.ask.take() else { return };
        if !allow { let _ = a.reply.send(Err(ControlError::PathDenied { path: a.path.display().to_string(), hint: "the user declined to open this file".into() })); return }
        self.sync(docs);
        let mut core = self.core.lock().unwrap();
        let _ = core.policy_mut().allow_file(&a.path);
        let _ = a.reply.send(core.execute(a.cmd));
    }

    /// Keep the protocol's tabs in step with the open documents (attach new, detach closed, user switch, user edits).
    fn sync(&mut self, docs: &mut [Doc]) {
        let core = self.core.clone();
        let Ok(mut core) = core.try_lock() else { return }; // a heavy command holds it: sync next frame
        let arcs: Vec<Arc<RwLock<Table>>> = docs.iter().map(|d| d.table_arc()).collect();
        let gone: Vec<usize> = (0..self.attached.len()).filter(|&i| !arcs.iter().any(|a| Arc::ptr_eq(a, &self.attached[i].table))).collect();
        for i in gone.into_iter().rev() { let a = self.attached.remove(i); core.detach_table(&a.tab) }
        for d in docs.iter() {
            let arc = d.table_arc();
            let pos = match self.attached.iter().position(|a| Arc::ptr_eq(&a.table, &arc)) {
                Some(p) => p,
                None => {
                    let path: Option<PathBuf> = d.path().map(|p| p.to_path_buf());
                    let info = core.attach_table(path, arc.clone());
                    self.attached.push(Attached { table: arc, tab: info.id, seen_version: d.version, write: false });
                    self.attached.len() - 1
                }
            };
            let a = &mut self.attached[pos];
            if a.write != d.agent_write { let _ = core.set_agent_write(&a.tab, d.agent_write); a.write = d.agent_write }
            if a.seen_version != d.version { a.seen_version = d.version; core.external_change(&a.tab) }
        }
    }

    /// A settings request waiting for the app (answer it with `answer_settings`).
    pub fn pending_settings(&self) -> Option<&SettingsReq> { self.settings.as_ref().map(|s| &s.0) }
    /// `Ok(page)` is sent to the agent as the current settings; `Err(why)` refuses (the user declined, or the config is invalid).
    pub fn answer_settings(&mut self, r: Result<csvedit_control::protocol::SettingsPage, String>) {
        if let Some((_, tx)) = self.settings.take() {
            let _ = tx.send(r.map(Reply::Settings).map_err(|message| ControlError::Io { message }));
        }
    }

    /// Name of the heavy command currently running on a worker (status bar chip), if any.
    pub fn running(&self) -> Option<&'static str> { self.running.as_ref().map(|r| r.name) }
    /// Test hook: pretend heavy commands take this long.
    pub fn set_heavy_delay(&mut self, d: Duration) { self.heavy_delay = d }
    /// The user pressed Cancel on the chip: the agent is answered at once. (The scan itself cannot be interrupted yet: core has no
    /// cancel flag in these commands, so it finishes in the background and its result is dropped; edits stay locked until then.)
    pub fn cancel_running(&mut self) {
        if let Some(r) = &self.running {
            r.abandoned.store(true, Ordering::SeqCst);
            let _ = r.reply.send(Err(ControlError::Io { message: "cancelled by the user in the csvedit window".into() }));
        }
    }

    /// Call once per UI frame, outside any table borrow. Never waits for a heavy command.
    pub fn pump(&mut self, docs: &mut [Doc]) {
        if self.running.as_ref().is_some_and(|r| !matches!(r.done.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))) {
            self.running = None;
            for d in docs.iter_mut() { d.set_agent_busy(false) }
        }
        self.sync(docs);
        while self.running.is_none() && self.ask.is_none() && self.settings.is_none() {
            let Ok((cmd, reply)) = self.rx.try_recv() else { break };
            if let Command::OpenFile { path, .. } = &cmd {
                // a file that is not open (and not already allowed) is the USER's decision, and becomes a real GUI tab
                let canon = std::path::Path::new(path).canonicalize().ok();
                let known = canon.as_ref().is_some_and(|c| docs.iter().any(|d| d.path().and_then(|p| p.canonicalize().ok()).as_ref() == Some(c)));
                if let (Some(c), false) = (canon, known) {
                    if self.core.lock().unwrap().policy_mut().check_read(path).is_err() {
                        if self.ask.is_some() { let _ = reply.send(Err(ControlError::BadArgument { message: "another open request is waiting for the user's answer".into() })); }
                        else { self.ask = Some(OpenAsk { path: c, cmd, reply }) }
                        continue;
                    }
                }
            }
            let mut history_tab: Option<String> = None;
            match cmd {
                Command::GetSettings => { self.settings = Some((SettingsReq::Get, reply)); continue }
                Command::SetSettings { theme, keys, .. } => { self.settings = Some((SettingsReq::Set { theme, keys }, reply)); continue }
                Command::ViewState { ref tab } => { let r = self.view_state(docs, tab); let _ = reply.send(r); continue }
                Command::SetViewState { ref tab, frozen, ref hidden, ref order, ref groups } => {
                    let r = self.set_view_state(docs, tab, frozen, hidden.clone(), order.clone(), groups.clone());
                    let _ = reply.send(r); continue
                }
                Command::Undo { ref tab } | Command::Redo { ref tab } => {
                    // the app's history also holds the column types, which the protocol core cannot see: take a type step here
                    let redo = matches!(cmd, Command::Redo { .. });
                    if let Some(r) = self.type_history(docs, tab, redo) { let _ = reply.send(r); continue }
                    history_tab = Some(tab.clone());
                }
                _ => {}
            }
            if is_heavy(&cmd) {
                let (core, delay) = (self.core.clone(), self.heavy_delay);
                let (dtx, drx) = channel();
                let abandoned = Arc::new(AtomicBool::new(false));
                let (ab, rep) = (abandoned.clone(), reply.clone());
                let name = cmd.name();
                std::thread::spawn(move || {
                    let mut c = core.lock().unwrap();
                    std::thread::sleep(delay);
                    let res = c.execute(cmd);
                    if !ab.load(Ordering::SeqCst) { let _ = rep.send(res); }
                    let _ = dtx.send(());
                });
                self.running = Some(Running { name, done: drx, reply, abandoned });
                for d in docs.iter_mut() { d.set_agent_busy(true) }
                break;
            }
            let write = cmd.is_write();
            let mut res = self.core.lock().unwrap().execute(cmd);
            // a table step: the protocol core counts the table only, the app also counts the type steps still to walk
            if let (Some(t), Ok(Reply::History { can_undo, can_redo, .. })) = (&history_tab, &mut res) { if let Ok(d) = self.doc_of(docs, t) { *can_undo = d.can_undo(); *can_redo = d.can_redo() } }
            let _ = reply.send(res);
            if write {
                // a write command may have changed any attached table: refresh the docs whose table content moved
                for d in docs.iter_mut() {
                    let arc = d.table_arc();
                    if let Some(a) = self.attached.iter_mut().find(|a| Arc::ptr_eq(&a.table, &arc)) {
                        d.external_touch();
                        a.seen_version = d.version; // our own refresh is not a user edit: the agent's views stay valid
                    }
                }
            }
        }
    }

    /// An agent undo / redo whose next step is a type change (needs the tab's write switch, like every write): `None` = not a type step.
    fn type_history(&mut self, docs: &mut [Doc], tab: &str, redo: bool) -> Option<Result<Reply, ControlError>> {
        let d = self.doc_of(docs, tab).ok()?;
        if !d.agent_write || !d.type_step_next(redo) { return None }
        let changed = if redo { d.redo() } else { d.undo() };
        if changed { self.core.lock().unwrap().note_event(if redo { csvedit_control::protocol::Event::AgentRedo { tab: tab.into() } } else { csvedit_control::protocol::Event::AgentUndo { tab: tab.into() } }) }
        let d = self.doc_of(docs, tab).ok()?;
        let r = Reply::History { tab: tab.into(), changed, can_undo: d.can_undo(), can_redo: d.can_redo(), dirty: d.is_dirty(), errors: d.error_count() };
        if let Some(a) = self.attached.iter_mut().find(|a| a.tab == tab) { a.seen_version = d.version }
        Some(Ok(r))
    }
    fn doc_of<'a>(&self, docs: &'a mut [Doc], tab: &str) -> Result<&'a mut Doc, ControlError> {
        let a = self.attached.iter().find(|a| a.tab == tab).ok_or_else(|| ControlError::UnknownTab { tab: tab.into() })?;
        docs.iter_mut().find(|d| Arc::ptr_eq(&d.table_arc(), &a.table)).ok_or_else(|| ControlError::UnknownTab { tab: tab.into() })
    }
    fn page(d: &Doc, tab: &str) -> Reply {
        let v = d.view_info();
        Reply::ViewState(csvedit_control::protocol::ViewStatePage {
            tab: tab.into(), frozen: v.frozen, hidden: v.hidden, order: v.order,
            groups: v.groups.into_iter().map(|(name, columns)| csvedit_control::protocol::GroupInfo { name, columns }).collect(),
            sidecar: d.path().map(|p| csvedit_core::Sidecar::path_for(p).display().to_string()), note: None,
        })
    }
    /// The grid owns the view state: answer from the document, not from the protocol's session copy.
    fn view_state(&self, docs: &mut [Doc], tab: &str) -> Result<Reply, ControlError> { let d = self.doc_of(docs, tab)?; Ok(Self::page(d, tab)) }
    fn set_view_state(&self, docs: &mut [Doc], tab: &str, frozen: Option<usize>, hidden: Option<Vec<String>>, order: Option<Vec<String>>, groups: Option<Vec<csvedit_control::protocol::GroupInfo>>) -> Result<Reply, ControlError> {
        let d = self.doc_of(docs, tab)?;
        if !d.agent_write { return Err(ControlError::WriteDisabled { tab: Some(tab.into()), command: "set_view_state".into() }) }
        let groups = groups.map(|g| g.into_iter().map(|x| (x.name, x.columns)).collect());
        d.apply_view(frozen, hidden, order, groups).map_err(|message| ControlError::BadArgument { message })?;
        Ok(Self::page(d, tab))
    }
}
