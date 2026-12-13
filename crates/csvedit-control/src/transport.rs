//! Local transport: line-delimited JSON over a Unix domain socket. No TCP.
//!
//! Security model: the socket and a per-launch random token file live in a private directory (0700, owned by the user),
//! both 0600. A client must present the token in its first line, so a process that can read the token file (= same user)
//! may connect. Not done: SO_PEERCRED / getpeereid check.
use crate::controller::Controller;
use crate::protocol::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `n` random bytes as hex (from /dev/urandom).
pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") { let _ = f.read_exact(&mut b); }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The private runtime directory: `$XDG_RUNTIME_DIR/csvedit`, else `$TMPDIR/csvedit-<uid>` (per-user on macOS).
pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x).join("csvedit"),
        None => std::env::temp_dir().join(format!("csvedit-{}", unsafe { libc::getuid() })),
    }
}

/// Create `dir` with mode 0700 if needed; refuse a directory not owned by us or accessible by others.
pub fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() { std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?; }
    let m = std::fs::symlink_metadata(dir)?;
    let uid = unsafe { libc::getuid() };
    if !m.is_dir() || m.uid() != uid || m.permissions().mode() & 0o077 != 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{} must be a directory owned by you with mode 0700", dir.display())));
    }
    Ok(())
}

fn read_line_limited(r: &mut impl BufRead, buf: &mut String) -> std::io::Result<usize> {
    buf.clear();
    let mut bytes = vec![];
    let n = r.by_ref().take(limits::MAX_LINE_BYTES as u64 + 1).read_until(b'\n', &mut bytes)?;
    if bytes.len() > limits::MAX_LINE_BYTES { return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "message too large")) }
    *buf = String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(n)
}

/// A running control server (the GUI starts one at launch). Dropping it stops the accept loop and removes the files.
pub struct ControlServer {
    pub socket: PathBuf,
    pub token_file: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl ControlServer {
    /// Bind in the default runtime dir.
    pub fn start(controller: Arc<Mutex<dyn Controller>>) -> std::io::Result<ControlServer> { Self::start_in(&runtime_dir(), controller) }

    pub fn start_in(dir: &Path, controller: Arc<Mutex<dyn Controller>>) -> std::io::Result<ControlServer> {
        ensure_private_dir(dir)?;
        let pid = std::process::id();
        let socket = dir.join(format!("csvedit-{pid}.sock"));
        let token_file = dir.join(format!("csvedit-{pid}.token"));
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_file(&token_file);
        let token = random_hex(32);
        {
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&token_file)?;
            f.write_all(token.as_bytes())?;
        }
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let accept = std::thread::spawn(move || {
            while !stop2.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let (c, tk, st) = (controller.clone(), token.clone(), stop2.clone());
                        std::thread::spawn(move || { let _ = serve_conn(s, c, &tk, st); });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        });
        Ok(ControlServer { socket, token_file, stop, accept: Some(accept) })
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.accept.take() { let _ = h.join(); }
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(&self.token_file);
    }
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn send<T: serde::Serialize>(w: &mut UnixStream, v: &T) -> std::io::Result<()> {
    let mut s = serde_json::to_string(v).map_err(std::io::Error::other)?;
    s.push('\n');
    w.write_all(s.as_bytes())?;
    w.flush()
}

fn serve_conn(stream: UnixStream, ctl: Arc<Mutex<dyn Controller>>, token: &str, stop: Arc<AtomicBool>) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut w = stream.try_clone()?;
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    // handshake: must arrive within 5 s
    let start = std::time::Instant::now();
    let hello: Hello = loop {
        match read_line_limited(&mut r, &mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => break match serde_json::from_str(&line) { Ok(h) => h, Err(_) => return send(&mut w, &HelloReply { ok: false, protocol: PROTOCOL_VERSION, server: "csvedit".into(), message: Some("bad hello".into()) }) },
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => { if start.elapsed() > Duration::from_secs(5) || stop.load(Ordering::Relaxed) { return Ok(()) } }
            Err(e) => return Err(e),
        }
    };
    if !ct_eq(&hello.token, token) || hello.protocol != PROTOCOL_VERSION {
        return send(&mut w, &HelloReply { ok: false, protocol: PROTOCOL_VERSION, server: "csvedit".into(), message: Some("bad token or protocol version".into()) });
    }
    send(&mut w, &HelloReply { ok: true, protocol: PROTOCOL_VERSION, server: format!("csvedit {}", env!("CARGO_PKG_VERSION")), message: None })?;
    ctl.lock().unwrap().on_agent_connected(&hello.client);
    let res = (|| -> std::io::Result<()> {
        loop {
            match read_line_limited(&mut r, &mut line) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => { if stop.load(Ordering::Relaxed) { return Ok(()) } continue }
                Err(e) => return Err(e),
            }
            let resp = match serde_json::from_str::<Request>(&line) {
                Ok(req) => Response { id: req.id, result: ctl.lock().unwrap().execute(req.command) },
                Err(e) => Response { id: 0, result: Err(ControlError::Protocol { message: format!("bad request: {e}") }) },
            };
            send(&mut w, &resp)?;
        }
    })();
    ctl.lock().unwrap().on_agent_disconnected();
    res
}

/// Sockets of running csvedit instances (newest first), with their token files.
pub fn discover(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut v: Vec<(std::time::SystemTime, PathBuf, PathBuf)> = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "sock") {
                let tok = p.with_extension("token");
                if tok.exists() { v.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p, tok)) }
            }
        }
    }
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, s, t)| (s, t)).collect()
}

/// A [`Controller`] that forwards every command to a running GUI over the socket (attached mode).
pub struct RemoteController {
    r: BufReader<UnixStream>,
    w: UnixStream,
    next: u64,
    pub server: String,
}

impl RemoteController {
    pub fn connect(socket: &Path, token_file: &Path, client: &str) -> std::io::Result<RemoteController> {
        let token = std::fs::read_to_string(token_file)?.trim().to_string();
        let s = UnixStream::connect(socket)?;
        s.set_read_timeout(Some(Duration::from_secs(120)))?;
        let mut w = s.try_clone()?;
        let mut r = BufReader::new(s);
        send(&mut w, &Hello { token, protocol: PROTOCOL_VERSION, client: client.into() })?;
        let mut line = String::new();
        read_line_limited(&mut r, &mut line)?;
        let reply: HelloReply = serde_json::from_str(&line).map_err(std::io::Error::other)?;
        if !reply.ok { return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, reply.message.unwrap_or_else(|| "refused".into()))) }
        Ok(RemoteController { r, w, next: 1, server: reply.server })
    }
    /// Connect to the newest running instance in the default runtime dir.
    pub fn connect_default(client: &str) -> std::io::Result<RemoteController> {
        let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, format!("no running csvedit found in {} (start the GUI first)", runtime_dir().display()));
        for (s, t) in discover(&runtime_dir()) {
            match Self::connect(&s, &t, client) { Ok(c) => return Ok(c), Err(e) => last = e }
        }
        Err(last)
    }
}

impl Controller for RemoteController {
    fn execute(&mut self, command: Command) -> Result<Reply, ControlError> {
        let id = self.next;
        self.next += 1;
        let io = |e: std::io::Error| ControlError::Io { message: format!("connection to csvedit lost: {e}") };
        send(&mut self.w, &Request { id, command }).map_err(io)?;
        let mut line = String::new();
        if read_line_limited(&mut self.r, &mut line).map_err(io)? == 0 { return Err(ControlError::Io { message: "csvedit closed the connection".into() }) }
        let resp: Response = serde_json::from_str(&line).map_err(|e| ControlError::Protocol { message: format!("bad response: {e}") })?;
        if resp.id != id && resp.id != 0 { return Err(ControlError::Protocol { message: format!("response id {} for request {id}", resp.id) }) }
        resp.result
    }
    fn drain_events(&mut self) -> Vec<Event> {
        match self.execute(Command::PollEvents) { Ok(Reply::Events { events }) => events, _ => vec![] }
    }
}
