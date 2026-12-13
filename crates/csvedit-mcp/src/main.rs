use csvedit_control::policy::PathPolicy;
use csvedit_control::protocol::OpenSpec;
use csvedit_control::transport::RemoteController;
use csvedit_control::{Controller, CoreController};
use csvedit_mcp::CsvServer;
use rmcp::{ServiceExt, transport::stdio};
use std::path::PathBuf;

const HELP: &str = "csvedit-mcp: MCP server (stdio) for CSV/TSV files, strict by default.

USAGE
  csvedit-mcp [OPTIONS] [FILE...]            headless: opens FILEs itself (csvedit-core)
  csvedit-mcp --attach [--socket P --token-file P]   drive a RUNNING csvedit GUI (Unix socket, no TCP)

OPTIONS (headless)
  --allow-write        enable edit/save/export tools (off by default: read-only)
  --allow-path DIR     also allow every file under DIR (default: only the FILEs given)
  --delimiter C|tab    delimiter for the FILEs (default: by extension; strict never guesses)
  --sniff              accept the sniffed delimiter
  --no-header          first row is data
  --allow FLAG         lenient feature (repeatable): ragged stray-quotes text-after-quote unterminated mixed-eol lossy-utf8 encoding-mismatch header-names
OPTIONS (attached)
  --attach             connect to the newest running GUI in the runtime directory
  --socket P --token-file P   explicit socket and token file
  In attached mode permissions (per-tab agent writes, allowed files) belong to the GUI; the flags above are refused.
  -h, --help   -V, --version";

fn die(m: &str) -> ! { eprintln!("csvedit-mcp: {m}\n\n{HELP}"); std::process::exit(2) }

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut files, mut dirs, mut allow_write, mut attach) = (vec![], vec![], false, false);
    let (mut socket, mut token): (Option<PathBuf>, Option<PathBuf>) = (None, None);
    let mut spec = OpenSpec::default();
    while let Some(a) = args.next() {
        let mut val = |n: &str| args.next().unwrap_or_else(|| die(&format!("{n} needs a value")));
        match a.as_str() {
            "-h" | "--help" => { println!("{HELP}"); return }
            "-V" | "--version" => { println!("csvedit-mcp {}", env!("CARGO_PKG_VERSION")); return }
            "--allow-write" => allow_write = true,
            "--allow-path" => dirs.push(PathBuf::from(val("--allow-path"))),
            "--delimiter" => spec.delimiter = Some(val("--delimiter")),
            "--sniff" => spec.sniff = true,
            "--no-header" => spec.header = Some(false),
            "--allow" => spec.allow.push(val("--allow")),
            "--attach" => attach = true,
            "--socket" => { socket = Some(PathBuf::from(val("--socket"))); attach = true }
            "--token-file" => token = Some(PathBuf::from(val("--token-file"))),
            s if s.starts_with('-') => die(&format!("unknown option {s}")),
            _ => files.push(PathBuf::from(a)),
        }
    }
    let ctl: Box<dyn Controller> = if attach {
        if allow_write || !dirs.is_empty() || !files.is_empty() { die("--allow-write, --allow-path and FILEs are headless options: in attached mode the GUI decides what the agent may do") }
        let c = match (&socket, &token) {
            (Some(s), Some(t)) => RemoteController::connect(s, t, "csvedit-mcp"),
            (None, None) => RemoteController::connect_default("csvedit-mcp"),
            _ => die("--socket and --token-file go together"),
        };
        match c { Ok(c) => { eprintln!("csvedit-mcp: attached to {}", c.server); Box::new(c) } Err(e) => { eprintln!("csvedit-mcp: cannot attach: {e}"); std::process::exit(1) } }
    } else {
        let mut policy = PathPolicy::new();
        for d in &dirs { if let Err(e) = policy.allow_dir(d) { die(&format!("--allow-path {}: {e}", d.display())) } }
        let mut c = CoreController::new(policy, allow_write);
        for f in &files {
            match c.open_user_file(f, &spec) { Ok(t) => eprintln!("csvedit-mcp: opened {} as {} ({} rows, {})", f.display(), t.id, t.rows, t.mode), Err(e) => { eprintln!("csvedit-mcp: {}: {}", f.display(), e.message()); std::process::exit(1) } }
        }
        eprintln!("csvedit-mcp: headless, agent writes {}", if allow_write { "ENABLED (--allow-write)" } else { "disabled (read-only)" });
        Box::new(c)
    };
    let service = CsvServer::new(ctl).serve(stdio()).await.unwrap_or_else(|e| { eprintln!("csvedit-mcp: failed to start: {e}"); std::process::exit(1) });
    let _ = service.waiting().await;
}
