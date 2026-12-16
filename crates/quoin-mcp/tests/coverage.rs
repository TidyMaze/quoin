//! Enforces "the MCP covers 100% of the app": every GUI action, every editing / analysis / export operation of core, query and
//! export must map to an MCP tool, to an `Edit` variant of propose_edits, or carry an explicit reason why it is not exposed.
//! A new `pub fn` or GUI action without an entry here fails the test. `cargo test -p quoin-mcp --test coverage -- --nocapture`
//! prints the table that README-mcp.md shows.
use std::collections::BTreeMap;
use std::path::Path;

enum C { Tool(&'static str), Edit(&'static str), Not(&'static str) }
use C::*;

fn root() -> &'static Path { Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")) }
fn pub_fns(rel: &str) -> Vec<String> {
    let s = std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let re = regex_lite(&s);
    re
}
// no regex dependency: scan lines for `pub fn name`
fn regex_lite(s: &str) -> Vec<String> {
    let mut v = vec![];
    for l in s.lines() {
        let t = l.trim_start();
        if let Some(r) = t.strip_prefix("pub fn ") { let n: String = r.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect(); v.push(n) }
    }
    v
}
fn actions() -> Vec<String> {
    let s = std::fs::read_to_string(root().join("crates/quoin-gui/src/keymap.rs")).unwrap();
    let a = s.find("actions! {").unwrap();
    let b = s[a..].find("\n}\n").unwrap() + a;
    let mut v = vec![];
    for part in s[a..b].split(';') {
        if let Some(i) = part.find("= \"") { let r = &part[i + 3..]; v.push(r[..r.find('"').unwrap()].to_string()) }
    }
    v
}

/// Fields of the GUI's `Config` (theme, keys, ai, control).
fn config_fields() -> Vec<String> {
    let s = std::fs::read_to_string(root().join("crates/quoin-gui/src/keymap.rs")).unwrap();
    let a = s.find("pub struct Config {").unwrap();
    let body = &s[a..a + s[a..].find("}\nimpl Default for Config").unwrap()];
    body.split("pub ").skip(2).filter_map(|p| p.split(':').next()).map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_')).collect()
}

fn table() -> BTreeMap<String, C> {
    let mut m: BTreeMap<String, C> = BTreeMap::new();
    let mut put = |k: &str, c: C| { assert!(m.insert(k.to_string(), c).is_none(), "duplicate entry {k}"); };
    // ---- GUI actions (keymap.rs)
    for a in ["move_up", "move_down", "move_left", "move_right", "extend_up", "extend_down", "extend_left", "extend_right", "page_up", "page_down", "row_start", "row_end", "first_row", "last_row", "select_all"] {
        put(&format!("action:{a}"), Not("cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill)"));
    }
    put("action:panel_types", Tool("set_column_settings")); put("action:panel_stats", Tool("column_stats")); put("action:panel_groupby", Tool("group_by")); put("action:panel_diff", Tool("diff_files"));
    put("action:panel_replace", Edit("replace")); put("action:panel_export", Tool("export")); put("action:panel_settings", Tool("set_settings"));
    put("action:edit", Edit("set_cell")); put("action:escape", Not("UI: closes a popup / cancels an edit; proposals are never applied until apply_edits"));
    put("action:delete", Edit("fill")); put("action:copy", Tool("read_range")); put("action:cut", Edit("fill"));
    put("action:paste", Edit("set_block")); put("action:undo", Tool("undo")); put("action:redo", Tool("redo"));
    put("action:save", Tool("save")); put("action:save_as", Tool("save_as")); put("action:open", Tool("open_file")); put("action:close_tab", Tool("close_tab"));
    put("action:next_tab", Not("UI: the agent addresses tabs by id (list_tabs)")); put("action:prev_tab", Not("UI: the agent addresses tabs by id (list_tabs)"));
    put("action:find", Tool("find")); put("action:find_next", Tool("find")); put("action:find_prev", Tool("find"));
    put("action:filter", Tool("filter")); put("action:clear_filter", Not("views are values: omit `view` to read the whole table"));
    put("action:insert_row_below", Edit("insert_row")); put("action:insert_row_above", Edit("insert_row")); put("action:delete_row", Edit("delete_row"));
    put("action:duplicate_row", Edit("duplicate_row")); put("action:move_row_up", Edit("move_row")); put("action:move_row_down", Edit("move_row"));
    put("action:insert_col_right", Edit("insert_column")); put("action:delete_col", Edit("delete_column")); put("action:duplicate_col", Edit("duplicate_column"));
    put("action:sort_asc", Tool("sort")); put("action:sort_desc", Tool("sort"));
    put("action:toggle_theme", Not("GUI appearance (theme.rs): irrelevant to data; the user's config"));
    put("action:toggle_errors", Tool("validate")); put("action:help", Not("the tool descriptions and README-mcp.md are the help"));
    // ---- core
    let internal = || Not("internal accessor / constructor, not a user feature");
    for f in ["is_owned", "from_bytes_chunked", "text", "raw", "cell_range", "ncols", "nrows", "row_len", "get", "resolve_col", "as_str", "name", "parse", "all", "names", "class", "revalidate",
        "new", "pct", "is_done", "col", "snapshot", "len", "is_empty", "is_disk", "from_vec", "to_vec", "auto", "stats_state", "stats_state_with", "stats_step", "poll", "wait_indexed", "is_indexing", "index_progress", "from_rows"] {
        put(&format!("core:{f}"), match f { "get" | "raw" | "text" | "cell_range" | "nrows" | "ncols" | "row_len" => Tool("read_range"), "poll" | "wait_indexed" | "is_indexing" | "index_progress" => Not("the headless open waits for the full index; attached tabs report rows in list_tabs"), "from_rows" | "from_bytes_chunked" => Not("test / library constructor"), _ => internal() });
    }
    for f in ["open", "open_lazy", "from_bytes"] { put(&format!("core:{f}"), Tool("open_file")); }
    for f in ["dialect", "encoding", "default_eol", "allow", "header_rows", "mode_label", "comment_lines", "eol_counts", "has_final_newline", "is_lossy", "header_names", "sniff_delimiter"] { put(&format!("core:{f}"), Tool("file_info")); }
    for f in ["is_dirty", "can_undo", "can_redo"] { put(&format!("core:{f}"), Tool("list_tabs")); }
    for f in ["errors", "error_count", "is_read_only"] { put(&format!("core:{f}"), Tool("validate")); }
    for f in ["write_to", "write_subset", "to_bytes"] { put(&format!("core:{f}"), Tool("export")); }
    put("core:write_as", Tool("save_as")); put("core:save", Tool("save")); put("core:save_with", Tool("save")); put("core:save_stream", Tool("save")); put("core:save_finish", Tool("save")); put("core:release_rows", internal()); put("core:check_disk", Tool("poll_events")); put("core:disk_state", Tool("poll_events")); put("core:changed_on_disk", Tool("poll_events")); put("core:column_stats_limit", Tool("column_stats"));
    for f in ["view_info", "apply_view"] { put(&format!("model:{f}"), Tool("view_state")); }
    for f in ["group_spans", "has_groups", "toggle_group", "ungroup", "group_selection", "group_at", "take_view_dirty", "persist_view"] { put(&format!("model:{f}"), Tool("set_view_state")); }
    put("model:start_save", Tool("save"));
    for f in ["fit_width", "type_label", "is_numeric_col", "fit_columns"] { put(&format!("model:{f}"), Not("UI: column display width and header type word; the agent reads types with column_settings and column_stats and sets the view with set_view_state")); }
    put("core:group", Tool("apply_edits")); put("core:undo", Tool("undo")); put("core:redo", Tool("redo")); put("core:repair", Tool("repair"));
    put("core:set_value", Edit("set_cell")); put("core:set_block", Edit("set_block")); put("core:fill", Edit("fill"));
    put("core:insert_row", Edit("insert_row")); put("core:delete_row", Edit("delete_row")); put("core:duplicate_row", Edit("duplicate_row")); put("core:move_row", Edit("move_row"));
    put("core:insert_col", Edit("insert_column")); put("core:delete_col", Edit("delete_column")); put("core:duplicate_col", Edit("duplicate_column")); put("core:move_col", Edit("move_column"));
    put("core:set_header", Edit("set_header")); put("core:set_encoding", Edit("set_encoding")); put("core:set_dialect", Edit("set_dialect")); put("core:set_eol", Edit("set_eol"));
    put("core:sort_by", Tool("sort")); put("core:filter_rows", Tool("filter")); put("core:filter_view", Tool("filter"));
    for f in ["sort_perm", "sort_perm_with", "sort_view", "sort_view_with"] { put(&format!("core:{f}"), Tool("sort")); }
    for f in ["column_stats", "column_stats_job", "column_stats_job_with"] { put(&format!("core:{f}"), Tool("column_stats")); }
    put("core:type_errors", Tool("type_errors")); put("core:distinct_values", Tool("distinct_values"));
    put("core:check_unique", Tool("check_unique")); put("core:check_unique_with", Tool("check_unique"));
    put("core:replace_preview", Edit("replace")); put("core:replace_all", Edit("replace"));
    // ---- query (DuckDB; tools answer `unsupported` in a build without the `sql` feature)
    for f in ["query", "query_limit", "spawn_query", "open", "register", "typed_view", "copy_select_to"] { put(&format!("query:{f}"), Tool("sql_query")); }
    put("query:group_by", Tool("group_by")); put("query:pivot", Tool("pivot")); put("query:join", Tool("join")); put("query:stats", Tool("table_stats")); put("query:diff", Tool("diff_files"));
    for f in ["lit", "qi", "unique_names", "from_env", "from_env_with", "free_space", "from_engine", "with_limits", "limits", "setting", "load_path", "columns", "total_rows", "page", "table_name", "db", "copy_to", "copy_to_sized", "try_result", "wait", "cancel"] {
        put(&format!("query:{f}"), Not("internal to quoin-query (limits, paging and cancellation are handled by sql_query)"));
    }
    // ---- export
    for f in ["write_json", "write_jsonl", "write_markdown", "write_csv", "write_sql_insert", "write_xlsx", "write_parquet", "write_result_parquet"] { put(&format!("export:{f}"), Tool("export")); }
    put("query:typed_view_spec", Tool("sql_query")); put("core:disk_changed", Tool("poll_events")); put("model:disk_changed", Tool("poll_events")); put("model:start_unique_key", Tool("set_column_settings"));
    for f in ["free_space", "part_path", "write_atomic", "write_atomic_stream"] { put(&format!("export:{f}"), Not("file-writing helper behind export / save_as (atomic temp + rename, free-space check)")); }
    for f in ["set_big_table_bytes", "is_big", "table_bytes"] { put(&format!("query:{f}"), Not("internal to quoin-query: picks the memory-bounded (spilling) plans for big tables; sql_query, group_by, join and diff apply it by themselves")); }
    for f in ["current_rss_mb", "allocator_free_mb", "live_rss_mb", "budget_limit_mb", "process_base_mb", "set_process_base_mb"] { put(&format!("query:{f}"), Not("internal to quoin-query: the 1 GB process-memory budget; every SQL tool applies it by itself")); }
    put("query:join_columns", Tool("join")); put("query:join_to_csv", Tool("join"));
    put("core:undo_depth", Tool("undo")); for f in ["can_undo", "can_redo"] { put(&format!("model:{f}"), Tool("undo")); }
    put("model:type_step_next", Tool("undo")); put("model:apply_type", Tool("set_column_settings")); put("model:text", Not("GUI-side text of an error in the interface language"));
    put("query:set_overlay_long_range", Not("internal to quoin-query: how an edited file-backed table is registered for SQL (overlay view)"));
    put("query:new", Tool("sql_query")); put("export:new", internal()); put("export:unique_names", internal());
    for f in ["md_escape"] { put(&format!("export:{f}"), internal()); }
    // ---- app settings (keymap.rs Config) and column / grid state (model.rs Doc)
    put("config:theme", Tool("get_settings")); put("config:lang", Tool("set_settings")); put("config:keys", Tool("set_settings")); put("config:contexts", Not("bindings of the grid / cell editor / SQL editor / panel / dialog contexts (ADR 0026) are edited in the settings panel; set_settings still sets the global ones"));
    put("config:ai", Not("the AI panel is off by default and is the user's decision; the MCP client is itself an AI"));
    put("config:control", Not("this switch is the agent socket itself: enabling it is the user's decision, never the agent's"));
    let ui = || Not("UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column");
    for f in ["table", "table_arc", "opts", "path", "title", "status", "set_status", "mode_label", "is_dirty", "is_read_only", "errors", "error_count", "badge", "error_groups", "jump_to_error"] {
        put(&format!("model:{f}"), match f { "mode_label" | "is_dirty" => Tool("list_tabs"), "is_read_only" | "errors" | "error_count" | "badge" | "error_groups" => Tool("validate"), "path" | "title" | "opts" | "table" | "table_arc" => Tool("file_info"), "jump_to_error" => Tool("read_range"), _ => ui() });
    }
    for f in ["new", "open", "open_lazy", "open_path", "add"] { put(&format!("model:{f}"), Tool("open_file")); }
    for f in ["nrows", "ncols", "trow", "tcol", "value", "header", "cell_preview", "preview", "copy_selection"] { put(&format!("model:{f}"), Tool("read_range")); }
    // redesign B+C (T39, T44, T46, T52)
    put("model:col_kind", Tool("column_settings")); put("model:error_marks", Tool("validate"));
    put("model:header_label", Not("UI: the name shown for a header cell that is empty ('(field N, no name)'); the cell is unchanged and read_range returns it as is"));
    for f in ["is_label_col", "toggle_label_col"] { put(&format!("model:{f}"), Not("UI: draws a column's values as pills (sidecar 'labels'); how a column looks, not data")); }
    for f in ["col_width", "set_col_width"] { put(&format!("model:{f}"), Not("pixel width of a column in the window: layout, not data")); }
    for f in ["frozen", "set_frozen", "hidden_count", "hide_col", "show_all_cols", "move_col_view"] { put(&format!("model:{f}"), Tool(if f.starts_with("set_") || matches!(f, "hide_col" | "show_all_cols" | "move_col_view") { "set_view_state" } else { "view_state" })); }
    for f in ["cursor", "selection", "in_selection", "move_cursor", "goto", "select_col", "select_all", "is_editing", "edit_text", "edit_target", "set_edit_text", "begin_edit", "begin_edit_header", "cancel_edit", "agent_busy", "set_agent_busy", "is_busy", "is_sorting", "job_kind", "job_progress", "cancel_job", "poll_jobs", "wait_job", "poll_index", "is_indexing", "index_progress", "external_touch", "acknowledge_disk", "last_search", "cur", "dirty_titles", "request_close", "column_completion_source"] {
        put(&format!("model:{f}"), match f { "column_completion_source" => Tool("complete_cell"), "dirty_titles" => Tool("list_tabs"), "request_close" => Tool("close_tab"), "acknowledge_disk" | "external_touch" => Tool("poll_events"), _ => ui() });
    }
    put("model:commit_edit", Edit("set_cell")); put("model:set_cell", Edit("set_cell")); put("model:clear_selection", Edit("fill")); put("model:fill_selection", Edit("fill")); put("model:paste", Edit("set_block"));
    put("model:insert_row", Edit("insert_row")); put("model:delete_rows", Edit("delete_row")); put("model:duplicate_row", Edit("duplicate_row")); put("model:move_row", Edit("move_row"));
    put("model:insert_col", Edit("insert_column")); put("model:delete_col", Edit("delete_column")); put("model:duplicate_col", Edit("duplicate_column"));
    put("model:sort", Tool("sort")); put("model:start_sort", Tool("sort")); put("model:set_filter", Tool("filter")); put("model:start_filter", Tool("filter")); put("model:clear_filter", Not("views are values: omit `view`"));
    put("model:filter_active", Tool("filter")); put("model:scan_filter", Tool("filter"));
    for f in ["search", "search_again", "start_find", "find_lazy", "scan_find"] { put(&format!("model:{f}"), Tool("find")); }
    put("model:set_delimiter", Edit("set_dialect")); put("model:set_always_quote", Edit("set_dialect")); put("model:set_encoding", Edit("set_encoding")); put("model:set_eol", Edit("set_eol")); put("model:set_header", Edit("set_header"));
    put("model:undo", Tool("undo")); put("model:redo", Tool("redo")); put("model:save", Tool("save")); put("model:save_as", Tool("save_as"));
    put("model:check_disk", Tool("poll_events")); put("model:reload", Tool("open_file")); put("model:close_forced", Tool("close_tab"));
    put("model:repair_preview", Tool("repair")); put("model:apply_repair", Tool("repair")); put("model:repair", Tool("repair")); put("model:parse_tsv", Edit("set_block"));
    // ---- sidecar <file>.quoin.json (column types, unique key, frozen / hidden / ordered / grouped columns)
    for f in ["to_spec", "from_spec", "type_of"] { put(&format!("sidecar:{f}"), Tool("column_settings")); }
    for f in ["set_type", "clear_type"] { put(&format!("sidecar:{f}"), Tool("set_column_settings")); }
    put("sidecar:load", Tool("column_settings")); put("sidecar:save", Tool("set_view_state")); put("sidecar:path_for", Tool("column_settings")); put("sidecar:is_empty", internal());
    m
}

#[test]
fn every_feature_has_a_tool_or_a_reason() {
    let table = table();
    let tools = quoin_mcp::CsvServer::tool_names();
    let edit_schema = serde_json::to_string(&schemars::schema_for!(quoin_control::Edit)).unwrap();
    let mut seen = vec![];
    for a in actions() { seen.push(format!("action:{a}")) }
    for f in config_fields() { seen.push(format!("config:{f}")) }
    for (p, prefix) in [("crates/quoin-core/src/table.rs", "core"), ("crates/quoin-core/src/ops.rs", "core"), ("crates/quoin-core/src/query.rs", "core"), ("crates/quoin-core/src/colstats.rs", "core"),
        ("crates/quoin-core/src/sort.rs", "core"), ("crates/quoin-core/src/store.rs", "core"), ("crates/quoin-core/src/types.rs", "core"), ("crates/quoin-core/src/validate.rs", "core"),
        ("crates/quoin-query/src/lib.rs", "query"), ("crates/quoin-query/src/analytics.rs", "query"), ("crates/quoin-export/src/lib.rs", "export"), ("crates/quoin-gui/src/model.rs", "model"), ("crates/quoin-core/src/sidecar.rs", "sidecar")] {
        for f in pub_fns(p) { seen.push(format!("{prefix}:{f}")) }
    }
    let mut missing = vec![];
    let mut broken = vec![];
    for k in &seen {
        match table.get(k) {
            None => missing.push(k.clone()),
            Some(Tool(t)) if !tools.iter().any(|x| x == t) => broken.push(format!("{k} -> tool {t} does not exist")),
            Some(Edit(e)) if !edit_schema.contains(&format!("\"{e}\"")) => broken.push(format!("{k} -> edit {e} does not exist")),
            _ => {}
        }
    }
    let stale: Vec<_> = table.keys().filter(|k| !seen.contains(k)).cloned().collect();
    println!("| feature | MCP |\n|---|---|");
    for k in &seen { if let Some(c) = table.get(k) { println!("| {k} | {} |", match c { Tool(t) => format!("tool `{t}`"), Edit(e) => format!("`propose_edits` edit `{e}`"), Not(r) => format!("not exposed: {r}") }) } }
    eprintln!("BROKEN: {broken:#?}");
    assert!(missing.is_empty(), "features with no tool and no reason: {missing:#?}");
    assert!(broken.is_empty(), "mapped to something that does not exist: {broken:#?}");
    assert!(stale.is_empty(), "table entries for features that no longer exist: {stale:?}");
}

#[test]
fn ai_features_are_listed_as_not_exposed() {
    let readme = std::fs::read_to_string(root().join("README-mcp.md")).unwrap();
    assert!(readme.contains("not exposed: the MCP client is itself an AI"), "README-mcp.md must list the AI features as not exposed");
}
