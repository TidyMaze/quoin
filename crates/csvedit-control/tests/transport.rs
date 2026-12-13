mod common;
use common::*;
use csvedit_control::transport::*;
use csvedit_control::*;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

struct Spy { inner: CoreController, connected: Arc<Mutex<Vec<String>>> }
impl Controller for Spy {
    fn execute(&mut self, c: Command) -> Result<Reply, ControlError> { self.inner.execute(c) }
    fn drain_events(&mut self) -> Vec<Event> { self.inner.drain_events() }
    fn on_agent_connected(&mut self, c: &str) { self.connected.lock().unwrap().push(format!("+{c}")) }
    fn on_agent_disconnected(&mut self) { self.connected.lock().unwrap().push("-".into()) }
}

fn short_dir() -> tempfile::TempDir {
    let d = tempfile::Builder::new().prefix("cv").tempdir_in("/tmp").unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

#[test]
fn socket_round_trip_permissions_and_agent_badge_hooks() {
    let f = fx(false);
    let path = f.write("p.csv", "a,b\n1,2\n");
    let log = Arc::new(Mutex::new(vec![]));
    let mut inner = CoreController::new(Default::default(), false);
    inner.policy_mut().allow_dir(f.dir.path()).unwrap();
    let ctl: Arc<Mutex<dyn Controller>> = Arc::new(Mutex::new(Spy { inner, connected: log.clone() }));
    let rt = short_dir();
    let server = ControlServer::start_in(rt.path(), ctl).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&server.socket), 0o600);
    assert_eq!(mode(&server.token_file), 0o600);
    assert_eq!(mode(rt.path()), 0o700);
    assert_eq!(std::fs::read_to_string(&server.token_file).unwrap().len(), 64);
    {
        let mut c = RemoteController::connect(&server.socket, &server.token_file, "test-agent").unwrap();
        let Reply::Opened { tab, .. } = c.execute(Command::OpenFile { path, spec: OpenSpec::default() }).unwrap() else { panic!() };
        let Reply::Range(r) = c.execute(Command::ReadRange { tab: tab.id.clone(), view: None, row: 1, rows: 1, col: 0, cols: 0 }).unwrap() else { panic!() };
        assert_eq!(r.rows[0].cells, vec!["1", "2"]);
        // permissions travel as errors; there is no remote way to flip them
        assert!(matches!(c.execute(Command::Save { tab: tab.id.clone() }), Err(ControlError::WriteDisabled { .. })));
        assert!(matches!(c.execute(Command::FileInfo { tab: "t9".into() }), Err(ControlError::UnknownTab { .. })));
        assert_eq!(c.drain_events(), vec![Event::TabOpened { tab: tab.id }]);
        assert_eq!(discover(rt.path()).len(), 1);
    }
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(*log.lock().unwrap(), vec!["+test-agent".to_string(), "-".to_string()]);
    let (s, t) = (server.socket.clone(), server.token_file.clone());
    drop(server);
    assert!(!s.exists() && !t.exists(), "files removed at shutdown");
}

#[test]
fn wrong_token_is_refused_and_tokens_are_per_launch() {
    let rt = short_dir();
    let mk = || -> ControlServer { ControlServer::start_in(rt.path(), Arc::new(Mutex::new(CoreController::new(Default::default(), false)))).unwrap() };
    let s1 = mk();
    let tok1 = std::fs::read_to_string(&s1.token_file).unwrap();
    let bad = rt.path().join("bad.token");
    std::fs::write(&bad, "0".repeat(64)).unwrap();
    let e = RemoteController::connect(&s1.socket, &bad, "x").err().expect("refused");
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    drop(s1);
    let s2 = mk();
    assert_ne!(tok1, std::fs::read_to_string(&s2.token_file).unwrap());
    assert!(RemoteController::connect(&s2.socket, &s2.token_file, "x").is_ok());
}

#[test]
fn a_directory_open_to_others_is_refused() {
    let rt = short_dir();
    std::fs::set_permissions(rt.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let r = ControlServer::start_in(rt.path(), Arc::new(Mutex::new(CoreController::new(Default::default(), false))));
    assert!(r.is_err());
}

#[test]
fn garbage_does_not_kill_the_server() {
    use std::io::{Read, Write};
    let rt = short_dir();
    let s = ControlServer::start_in(rt.path(), Arc::new(Mutex::new(CoreController::new(Default::default(), false)))).unwrap();
    let mut raw = std::os::unix::net::UnixStream::connect(&s.socket).unwrap();
    raw.write_all(b"not json\n").unwrap();
    let mut buf = String::new();
    raw.read_to_string(&mut buf).unwrap();
    assert!(buf.contains("\"ok\":false"));
    assert!(RemoteController::connect(&s.socket, &s.token_file, "x").is_ok());
}
