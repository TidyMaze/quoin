//! End to end: spawn the real `csvedit-mcp` binary and drive it over stdio with an MCP client (rmcp).
use csvedit_control::transport::ControlServer;
use csvedit_control::{Controller, CoreController};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ReadResourceRequestParams},
    service::RunningService,
    transport::{ConfigureCommandExt, TokioChildProcess},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Client = RunningService<RoleClient, ()>;

fn corpus(n: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/corpus").join(n) }
fn bin() -> &'static str { env!("CARGO_BIN_EXE_csvedit-mcp") }

async fn start(args: &[&str]) -> Client {
    let t = TokioChildProcess::new(tokio::process::Command::new(bin()).configure(|c| { c.args(args); })).expect("spawn csvedit-mcp");
    ().serve(t).await.expect("MCP handshake")
}
/// (is_error, payload): payload is the structured JSON, or {"text": ...} for errors.
async fn call(c: &Client, name: &'static str, args: Value) -> (bool, Value) {
    let p = CallToolRequestParams::new(name).with_arguments(args.as_object().cloned().unwrap_or_default());
    let r = c.call_tool(p).await.unwrap_or_else(|e| panic!("{name}: {e}"));
    let v = serde_json::to_value(&r).unwrap();
    let err = v["isError"].as_bool().unwrap_or(false);
    let text = v["content"][0]["text"].as_str().unwrap_or("").to_string();
    if err { (true, json!({"text": text, "structured": v["structuredContent"]})) } else { (false, v["structuredContent"].clone()) }
}
fn tmp_copy(dir: &Path, n: &str) -> String { let d = dir.join(n); std::fs::copy(corpus(n), &d).unwrap(); d.to_string_lossy().into_owned() }

const ALL_TOOLS: [&str; 37] = ["column_settings", "set_column_settings", "view_state", "set_view_state", "complete_cell", "complete_sql", "get_settings", "set_settings", "poll_events", "close_tab", "type_errors", "distinct_values", "check_unique", "group_by", "pivot", "join", "table_stats", "export_query", "list_tabs", "open_file", "file_info", "validate", "read_range", "find", "filter", "sort", "column_stats", "sql_query", "diff_files", "propose_edits", "apply_edits", "undo", "redo", "repair", "save", "save_as", "export"];

#[tokio::test]
async fn lists_every_tool_with_schema_and_description() {
    let c = start(&[]).await;
    let tools = c.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    let mut want: Vec<_> = ALL_TOOLS.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(names, want);
    for t in &tools {
        let v = serde_json::to_value(t).unwrap();
        assert!(v["description"].as_str().is_some_and(|d| d.len() > 20 && d.len() < 600), "{}: concise description", t.name);
        assert_eq!(v["inputSchema"]["type"], "object", "{}", t.name);
        let write = v["description"].as_str().unwrap().contains("[WRITE");
        let ro = v["annotations"]["readOnlyHint"].as_bool();
        assert_eq!(ro, Some(!write), "{}: readOnlyHint must match the WRITE marker", t.name);
    }
    let init = c.peer_info().unwrap();
    assert!(serde_json::to_string(&*init).unwrap().contains("STRICT"));
    c.cancel().await.unwrap();
}

#[tokio::test]
async fn headless_read_tools_on_corpus_files_and_writes_refused_by_default() {
    let d = tempfile::tempdir().unwrap();
    let ok = tmp_copy(d.path(), "ok_basic.csv");
    let bad = tmp_copy(d.path(), "bad_ragged_short.csv");
    let c = start(&[&ok, &bad]).await;
    let (e, tabs) = call(&c, "list_tabs", json!({})).await;
    assert!(!e);
    assert_eq!(tabs["tabs"].as_array().unwrap().len(), 2);
    assert_eq!(tabs["tabs"][0]["agent_write"], false);
    let (_, info) = call(&c, "file_info", json!({"tab": "t1"})).await;
    assert_eq!((info["tab"]["rows"].as_u64(), info["tab"]["mode"].as_str(), info["delimiter"].as_str()), (Some(2), Some("STRICT"), Some(",")));
    let (_, r) = call(&c, "read_range", json!({"tab": "t1", "row": 0, "rows": 2})).await;
    assert_eq!(r["rows"][0]["cells"], json!(["a", "b", "c"]));
    assert_eq!(r["rows"][1]["cells"], json!(["1", "2", "3"]));
    let (_, v) = call(&c, "validate", json!({"tab": "t2"})).await;
    assert_eq!((v["total"].as_u64(), v["items"][0]["class"].as_str(), v["items"][0]["line"].as_u64(), v["items"][0]["offset"].as_u64()), (Some(1), Some("ragged"), Some(2), Some(6)));
    let (_, f) = call(&c, "find", json!({"tab": "t1", "pattern": "^5$"})).await;
    assert_eq!((f["total"].as_u64(), f["items"][0]["row"].as_u64(), f["items"][0]["col"].as_u64()), (Some(1), Some(2), Some(2)));
    let (_, fl) = call(&c, "filter", json!({"tab": "t1", "pattern": "^4$", "column": "a"})).await;
    let (_, rv) = call(&c, "read_range", json!({"tab": "t1", "view": fl["view"], "row": 1})).await;
    assert_eq!(rv["rows"][0]["cells"], json!(["4", "5", "6"]));
    let (_, st) = call(&c, "column_stats", json!({"tab": "t1", "columns": ["a"]})).await;
    assert_eq!(st["columns"][0]["max"], "4");
    // errors are tool errors with an actionable message, not protocol failures
    let (e, m) = call(&c, "column_stats", json!({"tab": "t2"})).await;
    assert!(e && m["text"].as_str().unwrap().contains("read-only"), "{m}");
    // every write tool refused by default
    for (name, args) in [
        ("propose_edits", json!({"tab": "t1", "edits": [{"op": "set_cell", "row": 1, "column": "a", "value": "9"}]})),
        ("apply_edits", json!({"tab": "t1", "approval_id": "x"})), ("undo", json!({"tab": "t1"})), ("redo", json!({"tab": "t1"})),
        ("repair", json!({"tab": "t2", "class": "ragged"})), ("save", json!({"tab": "t1"})),
        ("save_as", json!({"tab": "t1", "path": d.path().join("x.csv")})), ("export", json!({"tab": "t1", "path": d.path().join("x.json"), "format": "json"})),
    ] {
        let (e, m) = call(&c, name, args).await;
        assert!(e && m["structured"]["code"] == "write_disabled" && m["text"].as_str().unwrap().contains("--allow-write"), "{name}: {m}");
    }
    assert_eq!(std::fs::read(&ok).unwrap(), std::fs::read(corpus("ok_basic.csv")).unwrap());
    assert!(!d.path().join("x.csv").exists() && !d.path().join("x.json").exists());
    // resources
    let res = c.list_all_resources().await.unwrap();
    let uris: Vec<_> = res.iter().map(|r| r.uri.clone()).collect();
    assert!(uris.contains(&"csvedit://tab/t2/errors".to_string()) && uris.contains(&"csvedit://tab/t1/schema".to_string()), "{uris:?}");
    let body = c.read_resource(ReadResourceRequestParams::new("csvedit://tab/t2/errors")).await.unwrap();
    let text = serde_json::to_string(&body).unwrap();
    assert!(text.contains("ragged") && text.contains("\\\"line\\\":2"), "{text}");
    assert!(c.read_resource(ReadResourceRequestParams::new("csvedit://tab/t9/schema")).await.is_err());
    c.cancel().await.unwrap();
}

#[tokio::test]
async fn path_sandbox_over_mcp() {
    let d = tempfile::tempdir().unwrap();
    let a = tmp_copy(d.path(), "ok_basic.csv");
    let other = tmp_copy(d.path(), "ok_crlf.csv");
    let c = start(&[&a]).await;
    let (e, m) = call(&c, "open_file", json!({"path": other})).await;
    assert!(e && m["structured"]["code"] == "path_denied" && m["text"].as_str().unwrap().contains("--allow-path"), "{m}");
    let (e, _) = call(&c, "diff_files", json!({"a_path": a, "b_path": other})).await;
    assert!(e);
    let p = CallToolRequestParams::new("diff_files").with_arguments(json!({"a_path": a}).as_object().cloned().unwrap());
    assert!(c.call_tool(p).await.is_err(), "missing b side is an invalid-params protocol error");
    c.cancel().await.unwrap();
    // widened by --allow-path
    let c = start(&[&a, "--allow-path", d.path().to_str().unwrap()]).await;
    let (e, _) = call(&c, "open_file", json!({"path": other})).await;
    assert!(!e);
    c.cancel().await.unwrap();
}

#[tokio::test]
async fn allow_write_propose_apply_undo_save_and_strict_refusal() {
    let d = tempfile::tempdir().unwrap();
    let ok = tmp_copy(d.path(), "ok_basic.csv");
    let bad = tmp_copy(d.path(), "bad_ragged_short.csv");
    let c = start(&["--allow-write", &ok, &bad]).await;
    let (_, p) = call(&c, "propose_edits", json!({"tab": "t1", "edits": [{"op": "set_cell", "row": 1, "column": "b", "value": "20"}]})).await;
    assert_eq!(p["total_changes"], 1);
    assert_eq!((p["changes"][0]["before"].as_str(), p["changes"][0]["after"].as_str()), (Some("2"), Some("20")));
    assert_eq!(std::fs::read(&ok).unwrap(), std::fs::read(corpus("ok_basic.csv")).unwrap(), "propose changes nothing");
    let id = p["approval_id"].clone();
    let (e, a) = call(&c, "apply_edits", json!({"tab": "t1", "approval_id": id})).await;
    assert!(!e && a["changes"] == 1 && a["dirty"] == true, "{a}");
    let (_, s) = call(&c, "save", json!({"tab": "t1"})).await;
    assert!(s["bytes"].as_u64().unwrap() > 0);
    assert_eq!(std::fs::read_to_string(&ok).unwrap(), "a,b,c\n1,20,3\n4,5,6\n");
    // undo then the table is back (in memory), file keeps the saved content until the next save
    let (_, u) = call(&c, "undo", json!({"tab": "t1"})).await;
    assert_eq!(u["changed"], true);
    // strict save refusal
    let (e, m) = call(&c, "save", json!({"tab": "t2"})).await;
    assert!(e && m["structured"]["code"] == "strict_errors" && m["text"].as_str().unwrap().contains("Nothing was written"), "{m}");
    assert_eq!(std::fs::read(&bad).unwrap(), std::fs::read(corpus("bad_ragged_short.csv")).unwrap());
    // repair: preview then apply, then save works
    let (_, pr) = call(&c, "repair", json!({"tab": "t2", "class": "ragged"})).await;
    assert_eq!(pr["kind"], "repair");
    let (e, _) = call(&c, "repair", json!({"tab": "t2", "class": "ragged", "approval_id": pr["approval_id"]})).await;
    assert!(!e);
    let (e, _) = call(&c, "save", json!({"tab": "t2"})).await;
    assert!(!e);
    assert_eq!(std::fs::read_to_string(&bad).unwrap(), "a,b,c\n1,2,\n");
    // export
    let (e, x) = call(&c, "export", json!({"tab": "t2", "path": d.path().join("o.jsonl"), "format": "jsonl"})).await;
    assert!(!e && x["rows"] == 1, "{x}");
    c.cancel().await.unwrap();
}

#[tokio::test]
async fn bad_arguments_are_errors_not_crashes() {
    let d = tempfile::tempdir().unwrap();
    let ok = tmp_copy(d.path(), "ok_basic.csv");
    let c = start(&[&ok]).await;
    let p = CallToolRequestParams::new("read_range").with_arguments(json!({"tab": 5}).as_object().cloned().unwrap());
    let r = c.call_tool(p).await;
    assert!(r.is_err() || r.unwrap().is_error == Some(true), "wrong argument type must be reported as an error");
    let (e, m) = call(&c, "read_range", json!({"tab": "t1", "row": 999})).await;
    assert!(!e && m["rows"].as_array().unwrap().is_empty() && m["next_row"].is_null(), "{m}");
    let (e, m) = call(&c, "find", json!({"tab": "t1", "pattern": "("})).await;
    assert!(e && m["text"].as_str().unwrap().contains("regex"), "{m}");
    let (e, _) = call(&c, "file_info", json!({"tab": "nope"})).await;
    assert!(e);
    // still alive
    let (e, _) = call(&c, "list_tabs", json!({})).await;
    assert!(!e);
    c.cancel().await.unwrap();
}

#[tokio::test]
async fn attached_mode_drives_a_running_gui_over_the_socket() {
    let d = tempfile::tempdir().unwrap();
    let file = tmp_copy(d.path(), "ok_basic.csv");
    // this test process plays the GUI: it owns the controller, the user's write switch and the server side
    let mut core = CoreController::new(Default::default(), false);
    core.policy_mut().allow_dir(d.path()).unwrap();
    core.open_user_file(Path::new(&file), &Default::default()).unwrap();
    let gui = Arc::new(Mutex::new(core));
    let rt = tempfile::Builder::new().prefix("cv").tempdir_in("/tmp").unwrap();
    std::fs::set_permissions(rt.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let dynctl: Arc<Mutex<dyn Controller>> = gui.clone();
    let server = ControlServer::start_in(rt.path(), dynctl).unwrap();
    let (sock, tok) = (server.socket.to_str().unwrap().to_string(), server.token_file.to_str().unwrap().to_string());
    let c = start(&["--attach", "--socket", &sock, "--token-file", &tok]).await;
    let (_, tabs) = call(&c, "list_tabs", json!({})).await;
    assert_eq!(tabs["tabs"][0]["name"], "ok_basic.csv");
    assert_eq!(tabs["tabs"][0]["agent_write"], false);
    let edit = json!({"tab": "t1", "edits": [{"op": "set_cell", "row": 2, "column": "c", "value": "60"}]});
    let (e, m) = call(&c, "propose_edits", edit.clone()).await;
    assert!(e && m["structured"]["code"] == "write_disabled", "the GUI user has not enabled agent writes: {m}");
    // the user flips the switch in the GUI
    gui.lock().unwrap().set_agent_write("t1", true).unwrap();
    let (_, p) = call(&c, "propose_edits", edit).await;
    let (e, _) = call(&c, "apply_edits", json!({"tab": "t1", "approval_id": p["approval_id"]})).await;
    assert!(!e);
    // visible in the GUI: the table changed and an event says the agent did it
    {
        let mut g = gui.lock().unwrap();
        assert_eq!(g.table("t1").unwrap().get(2, 2), "60");
        assert!(g.drain_events().iter().any(|ev| matches!(ev, csvedit_control::Event::AgentEdit { tab, .. } if tab == "t1")));
    }
    // and undoable from the GUI side too (same history)
    let (_, u) = call(&c, "undo", json!({"tab": "t1"})).await;
    assert_eq!(u["changed"], true);
    assert_eq!(gui.lock().unwrap().table("t1").unwrap().get(2, 2), "6");
    c.cancel().await.unwrap();
    drop(server);
}

#[tokio::test]
async fn attached_mode_refuses_headless_permission_flags_and_missing_gui() {
    let out = tokio::process::Command::new(bin()).args(["--attach", "--allow-write"]).output().await.unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("the GUI decides"));
    let rt = tempfile::tempdir().unwrap();
    let out = tokio::process::Command::new(bin()).args(["--attach"]).env("XDG_RUNTIME_DIR", rt.path()).output().await.unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot attach"));
}

#[tokio::test]
async fn stdout_carries_only_protocol() {
    // a bad flag must exit with usage on stderr and nothing on stdout
    let out = tokio::process::Command::new(bin()).arg("--nope").output().await.unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}
