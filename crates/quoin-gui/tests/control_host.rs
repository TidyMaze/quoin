#![cfg(feature = "control")]
use quoin_control::protocol::*;
use quoin_control::transport::RemoteController;
use quoin_control::Controller;
use quoin_core::{Dialect, Table};
use quoin_gui::control_host::ControlHost;
use quoin_gui::model::Doc;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

/// Unix socket paths are short (104 bytes on macOS) and the runtime dir must be 0700.
fn short_dir() -> tempfile::TempDir {
    let d = tempfile::Builder::new().prefix("cv").tempdir_in("/tmp").unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn doc() -> Doc {
    let d = Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
    let rows = [["id", "n"], ["1", "a"], ["2", "b"]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
    Doc::new(Table::from_rows(rows, d), None)
}
/// Run `f` as the agent on its own thread while this thread plays the UI loop (pump every few ms).
fn with_agent<T: Send + 'static>(host: &mut ControlHost, docs: &mut [Doc], f: impl FnOnce(RemoteController) -> T + Send + 'static) -> T {
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let h = std::thread::spawn(move || f(RemoteController::connect(&s, &t, "test-agent").unwrap()));
    while !h.is_finished() { host.pump(docs); std::thread::sleep(Duration::from_millis(2)) }
    host.pump(docs);
    h.join().unwrap()
}
fn set(tab: &str, row: usize, v: &str) -> Edit { Edit::SetCell { row, column: "n".into(), value: v.into() } }
fn tab_of(c: &mut RemoteController) -> String { let Ok(Reply::Tabs { tabs }) = c.execute(Command::ListTabs) else { panic!() }; tabs[0].id.clone() }

#[test]
fn an_agent_lists_and_reads_the_open_tab() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    let v = with_agent(&mut host, &mut docs, |mut c| {
        let t = tab_of(&mut c);
        let Ok(Reply::Range(r)) = c.execute(Command::ReadRange { tab: t, view: None, row: 1, rows: 2, col: 0, cols: 0 }) else { panic!() };
        r.rows.iter().map(|r| r.cells.join("|")).collect::<Vec<_>>()
    });
    assert_eq!(v, vec!["1|a", "2|b"]);
}
#[test]
fn writes_need_the_user_switch_and_are_one_undo_step() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    // 1. switch off (default): refused, nothing changed
    let denied = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::ProposeEdits { tab: t.clone(), edits: vec![set(&t, 1, "X")] }) });
    assert!(matches!(denied, Err(ControlError::WriteDisabled { .. })), "{denied:?}");
    assert_eq!(docs[0].value(0, 1), "a");
    // 2. user turns the switch on: two edits, applied as ONE undo step, visible in the grid's own Doc
    docs[0].agent_write = true;
    with_agent(&mut host, &mut docs, |mut c| {
        let t = tab_of(&mut c);
        let Ok(Reply::Proposal(p)) = c.execute(Command::ProposeEdits { tab: t.clone(), edits: vec![set(&t, 1, "X"), set(&t, 2, "Y")] }) else { panic!() };
        c.execute(Command::ApplyEdits { tab: t, approval_id: p.approval_id }).unwrap();
    });
    assert_eq!((docs[0].value(0, 1), docs[0].value(1, 1)), ("X".into(), "Y".into()));
    assert!(docs[0].undo());
    assert_eq!((docs[0].value(0, 1), docs[0].value(1, 1)), ("a".into(), "b".into()), "one user undo reverts both agent edits");
}
#[test]
fn a_user_edit_makes_the_agents_view_stale() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let mut got = None;
    let h = std::thread::spawn(move || {
        let mut c = RemoteController::connect(&s, &t, "a").unwrap();
        let t = tab_of(&mut c);
        let Ok(Reply::View(v)) = c.execute(Command::Filter { tab: t.clone(), pattern: "a".into(), column: None, ignore_case: false, invert: false, view: None }) else { panic!() };
        (c, t, v.view)
    });
    while !h.is_finished() { host.pump(&mut docs); std::thread::sleep(Duration::from_millis(2)) }
    let (mut c, t, view) = h.join().unwrap();
    docs[0].set_cell(0, 1, "Z");
    host.pump(&mut docs);
    let h2 = std::thread::spawn(move || { let r = c.execute(Command::ReadRange { tab: t, view: Some(view), row: 1, rows: 1, col: 0, cols: 0 }); r });
    while !h2.is_finished() { host.pump(&mut docs); std::thread::sleep(Duration::from_millis(2)) }
    got.replace(h2.join().unwrap());
    assert!(matches!(got.unwrap(), Err(ControlError::Stale { .. })));
}
#[test]
fn connection_state_is_visible_for_the_badge() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    assert!(!host.agent_connected());
    let c = with_agent(&mut host, &mut docs, |mut c| { let _ = c.execute(Command::ListTabs); c });
    // the connection is up while `c` lives
    for _ in 0..50 { host.pump(&mut docs); if host.agent_connected() { break } std::thread::sleep(Duration::from_millis(5)) }
    assert!(host.agent_connected());
    assert_eq!(host.agent_name().as_deref(), Some("test-agent"));
    drop(c);
    for _ in 0..200 { host.pump(&mut docs); if !host.agent_connected() { break } std::thread::sleep(Duration::from_millis(5)) }
    assert!(!host.agent_connected());
}

fn csv_file(dir: &std::path::Path, name: &str) -> std::path::PathBuf { let p = dir.join(name); std::fs::write(&p, "a,b\n1,2\n").unwrap(); p }
fn ask_open(host: &mut ControlHost, docs: &mut Vec<Doc>, path: std::path::PathBuf) -> (std::thread::JoinHandle<Result<Reply, ControlError>>, std::path::PathBuf) {
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let p = path.to_string_lossy().into_owned();
    let h = std::thread::spawn(move || RemoteController::connect(&s, &t, "agent").unwrap().execute(Command::OpenFile { path: p, spec: OpenSpec { delimiter: Some(",".into()), ..Default::default() } }));
    for _ in 0..400 { host.pump(docs); if host.pending_open().is_some() { break } std::thread::sleep(Duration::from_millis(5)) }
    (h, path)
}
#[test]
fn an_agent_open_file_waits_for_the_user_and_opens_a_real_gui_tab() {
    let dir = short_dir();
    let f = csv_file(dir.path(), "new.csv");
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    let (h, path) = ask_open(&mut host, &mut docs, f.clone());
    assert_eq!(host.pending_open().as_deref(), Some(f.canonicalize().unwrap().as_path()), "the UI is asked; nothing opened yet");
    assert_eq!(docs.len(), 1);
    assert!(!h.is_finished(), "the agent waits for the user's answer");
    // the user accepts: the GUI opens the file as an ordinary tab, then tells the host
    docs.push(Doc::open(&path, &quoin_core::OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap());
    host.complete_open(true, &mut docs);
    let r = h.join().unwrap();
    let Ok(Reply::Opened { tab, .. }) = r else { panic!("{r:?}") };
    assert_eq!(tab.rows, 1);
    assert_eq!(docs.len(), 2, "one app, one set of tabs");
    assert!(host.pending_open().is_none());
}
#[test]
fn a_declined_open_is_refused_and_opens_nothing() {
    let dir = short_dir();
    let f = csv_file(dir.path(), "no.csv");
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    let (h, _) = ask_open(&mut host, &mut docs, f);
    host.complete_open(false, &mut docs);
    assert!(matches!(h.join().unwrap(), Err(ControlError::PathDenied { .. })));
    assert_eq!(docs.len(), 1);
}

#[test]
fn heavy_agent_commands_run_off_the_ui_thread_and_lock_user_edits_meanwhile() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    host.set_heavy_delay(Duration::from_millis(400)); // stands for a long scan
    let mut docs = vec![doc()];
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let h = std::thread::spawn(move || {
        let mut c = RemoteController::connect(&s, &t, "agent").unwrap();
        let tab = tab_of_remote(&mut c);
        c.execute(Command::Find { tab, pattern: "b".into(), column: None, ignore_case: false, view: None, offset: 0, limit: 0 })
    });
    let t0 = std::time::Instant::now();
    let mut saw_running = false;
    while !h.is_finished() {
        let t1 = std::time::Instant::now();
        host.pump(&mut docs);
        assert!(t1.elapsed() < Duration::from_millis(150), "pump must never wait for a heavy command");
        if let Some(name) = host.running() {
            saw_running = true;
            assert_eq!(name, "find");
            assert!(docs[0].agent_busy(), "user edits are refused while the agent scans");
            assert!(docs[0].begin_edit(None).is_err());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_running && t0.elapsed() >= Duration::from_millis(400));
    assert!(matches!(h.join().unwrap(), Ok(Reply::Matches(_))));
    host.pump(&mut docs);
    assert!(host.running().is_none());
    assert!(!docs[0].agent_busy());
    assert!(docs[0].begin_edit(None).is_ok(), "editing is back once the scan is done");
}
#[test]
fn cancelling_a_heavy_command_answers_the_agent_at_once() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    host.set_heavy_delay(Duration::from_millis(600));
    let mut docs = vec![doc()];
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let h = std::thread::spawn(move || {
        let mut c = RemoteController::connect(&s, &t, "agent").unwrap();
        let tab = tab_of_remote(&mut c);
        c.execute(Command::ColumnStats { tab, columns: vec![] })
    });
    for _ in 0..200 { host.pump(&mut docs); if host.running().is_some() { break } std::thread::sleep(Duration::from_millis(5)) }
    assert!(host.running().is_some());
    host.cancel_running();
    let r = h.join().unwrap();
    assert!(matches!(r, Err(ControlError::Io { .. })), "{r:?}");
}
fn tab_of_remote(c: &mut RemoteController) -> String { let Ok(Reply::Tabs { tabs }) = c.execute(Command::ListTabs) else { panic!() }; tabs[0].id.clone() }

#[test]
fn view_state_is_answered_from_the_grid_and_set_needs_the_write_switch() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    docs[0].set_frozen(1);
    let Ok(Reply::ViewState(v)) = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::ViewState { tab: t }) }) else { panic!() };
    assert_eq!((v.frozen, v.order.clone()), (1, vec!["id".to_string(), "n".into()]));
    let set = |hidden: Vec<String>| move |mut c: RemoteController| { let t = tab_of(&mut c); c.execute(Command::SetViewState { tab: t, frozen: None, hidden: Some(hidden), order: None, groups: None }) };
    let denied = with_agent(&mut host, &mut docs, set(vec!["n".into()]));
    assert!(matches!(denied, Err(ControlError::WriteDisabled { .. })), "{denied:?}");
    assert_eq!(docs[0].ncols(), 2);
    docs[0].agent_write = true;
    let Ok(Reply::ViewState(v)) = with_agent(&mut host, &mut docs, set(vec!["n".into()])) else { panic!() };
    assert_eq!((v.hidden, docs[0].ncols()), (vec!["n".to_string()], 1)); // the visible grid changed, not a session copy
    let bad = with_agent(&mut host, &mut docs, set(vec!["nope".into()]));
    assert!(matches!(bad, Err(ControlError::BadArgument { .. })), "{bad:?}");
}

#[test]
fn settings_commands_are_handed_to_the_app_which_answers() {
    use quoin_gui::control_host::SettingsReq;
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs: Vec<Doc> = vec![];
    let (s, t) = (host.socket().to_path_buf(), host.token_file().to_path_buf());
    let h = std::thread::spawn(move || {
        let mut c = RemoteController::connect(&s, &t, "test-agent").unwrap();
        let a = c.execute(Command::GetSettings);
        let b = c.execute(Command::SetSettings { theme: Some("light".into()), lang: Some("fr".into()), keys: None, vim_removed: () });
        (a, b)
    });
    let mut seen = vec![];
    while !h.is_finished() {
        host.pump(&mut docs);
        if let Some(req) = host.pending_settings() {
            seen.push(matches!(req, SettingsReq::Get));
            let page = SettingsPage { theme: "dark".into(), lang: "en".into(), keys: Default::default(), actions: vec!["save".into()] };
            if matches!(req, SettingsReq::Get) { host.answer_settings(Ok(page)) } else { host.answer_settings(Err("the user declined".into())) }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (a, b) = h.join().unwrap();
    assert!(matches!(a, Ok(Reply::Settings(_))), "{a:?}");
    assert!(b.is_err(), "{b:?}");
    assert_eq!(seen, vec![true, false]);
}

#[test]
fn an_agent_undo_and_redo_also_walk_the_type_changes() {
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    docs[0].agent_write = true;
    // an edit, then a type change by the user
    docs[0].set_cell(0, 1, "Z");
    docs[0].apply_type("n", Some(quoin_core::TypeSpec::auto(quoin_core::ColType::Text)), false).unwrap();
    let r = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::Undo { tab: t }) });
    let Ok(Reply::History { changed, can_undo, can_redo, .. }) = r else { panic!("{r:?}") };
    assert!(changed && can_undo && can_redo);
    assert!(docs[0].types.get("n").is_none(), "the agent's undo took back the type first");
    assert_eq!(docs[0].value(0, 1), "Z", "the cell edit is still there");
    let r = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::Undo { tab: t }) });
    assert!(matches!(r, Ok(Reply::History { changed: true, .. })));
    assert_eq!(docs[0].value(0, 1), "a");
    let r = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::Redo { tab: t.clone() }).unwrap(); c.execute(Command::Redo { tab: t }) });
    assert!(matches!(r, Ok(Reply::History { changed: true, can_redo: false, .. })), "{r:?}");
    assert_eq!(docs[0].types.get("n").unwrap().ty, quoin_core::ColType::Text);
    // switch off: refused, nothing moves
    docs[0].agent_write = false;
    let r = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::Undo { tab: t }) });
    assert!(matches!(r, Err(ControlError::WriteDisabled { .. })), "{r:?}");
    assert!(docs[0].types.get("n").is_some());
}

#[test]
fn an_agent_undo_of_a_type_fires_the_event_and_the_flags_count_a_pending_type_step() {
    use quoin_control::protocol::Event;
    let dir = short_dir();
    let mut host = ControlHost::start_in(dir.path()).unwrap();
    let mut docs = vec![doc()];
    docs[0].agent_write = true;
    // a type change first, then a cell edit: the type step is older than the edit
    docs[0].apply_type("n", Some(quoin_core::TypeSpec::auto(quoin_core::ColType::Text)), false).unwrap();
    docs[0].set_cell(0, 1, "Z");
    // undo of the EDIT (table step): the type step is still pending, so can_undo must stay true
    let r = with_agent(&mut host, &mut docs, |mut c| { let t = tab_of(&mut c); c.execute(Command::Undo { tab: t }) });
    let Ok(Reply::History { changed, can_undo, can_redo, .. }) = r else { panic!("{r:?}") };
    assert!(changed && can_redo);
    assert!(can_undo, "a pending type step counts for can_undo");
    // undo of the TYPE step, then the events must list both undos
    let r = with_agent(&mut host, &mut docs, |mut c| {
        let t = tab_of(&mut c);
        let r = c.execute(Command::Undo { tab: t });
        let ev = c.execute(Command::PollEvents);
        (r, ev)
    });
    assert!(matches!(r.0, Ok(Reply::History { changed: true, can_undo: false, .. })), "{:?}", r.0);
    let Ok(Reply::Events { events }) = r.1 else { panic!("{:?}", r.1) };
    let undos = events.iter().filter(|e| matches!(e, Event::AgentUndo { .. })).count();
    assert_eq!(undos, 2, "one AgentUndo per undo, the type step included: {events:?}");
}
