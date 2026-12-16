use quoin_control::protocol::*;
use quoin_control::Controller;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::{Arc, Mutex};

const INSTRUCTIONS: &str = "\
CSV/TSV editor control. STRICT by default: files with errors open READ-ONLY and nothing is ever fixed silently.
Conventions: rows and columns are 1-based; row 0 is the header row; a column is a header name or a 1-based number. Every list is paged (use next_* / offset) and capped.
Start with list_tabs / open_file, then file_info and validate. Read with read_range (a window, never the whole file); find/filter/sort return non-destructive VIEWS (pass `view` to read_range/export).
Writing is DISABLED unless the user enabled it for the tab (see list_tabs agent_write): propose_edits returns a preview and an approval_id (nothing changes), apply_edits applies it as one undo step, repair previews a fix by error class first. save refuses while strict errors remain. All paths must be files the user opened or allowed.";

fn mcp_uri(tab: &str, what: &str) -> String { format!("quoin://tab/{tab}/{what}") }

#[derive(Clone)]
pub struct CsvServer {
    ctl: Arc<Mutex<Box<dyn Controller>>>,
    tool_router: ToolRouter<Self>,
}

fn ok(r: Reply) -> Result<CallToolResult, ErrorData> {
    let v = serde_json::to_value(&r).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    Ok(CallToolResult::structured(v))
}
fn fail(e: ControlError) -> CallToolResult {
    let mut r = CallToolResult::error(vec![ContentBlock::text(format!("{} [{}]", e.message(), e.code()))]);
    r.structured_content = serde_json::to_value(&e).ok();
    r
}

impl CsvServer {
    /// Names of every tool the server registers (used by the coverage test).
    pub fn tool_names() -> Vec<String> { Self::tool_router().list_all().iter().map(|t| t.name.to_string()).collect() }
    pub fn new(ctl: Box<dyn Controller>) -> Self { CsvServer { ctl: Arc::new(Mutex::new(ctl)), tool_router: Self::tool_router() } }

    /// Run one command on the controller off the async threads.
    pub async fn run(&self, cmd: Command) -> Result<Reply, ControlError> {
        let ctl = self.ctl.clone();
        tokio::task::spawn_blocking(move || ctl.lock().unwrap_or_else(|p| p.into_inner()).execute(cmd))
            .await
            .map_err(|e| ControlError::Io { message: format!("internal error: {e}") })?
    }
    async fn call(&self, cmd: Command) -> Result<CallToolResult, ErrorData> {
        match self.run(cmd).await { Ok(r) => ok(r), Err(e) => Ok(fail(e)) }
    }
}

// ------------------------------------------------------------------ argument schemas
#[derive(Deserialize, JsonSchema)]
struct TabArgs {
    /// Tab id from list_tabs / open_file (e.g. "t1").
    tab: String,
}
#[derive(Deserialize, JsonSchema)]
struct OpenArgs {
    /// Path of a file the user opened or passed on the command line (or under an allowed directory).
    path: String,
    /// One character or "tab". Strict mode never guesses the delimiter: required unless the extension is .csv/.tsv, or set `sniff`.
    delimiter: Option<String>,
    /// Accept the sniffed delimiter.
    sniff: Option<bool>,
    /// Does the first row hold column names? Default true.
    header: Option<bool>,
    /// "utf-16le" or "utf-16be" to read a UTF-16 file explicitly.
    encoding: Option<String>,
    /// Lenient features to allow (default none = STRICT): ragged, stray-quotes, text-after-quote, unterminated, mixed-eol, lossy-utf8, encoding-mismatch, header-names.
    allow: Option<Vec<String>>,
}
#[derive(Deserialize, JsonSchema)]
struct ValidateArgs {
    tab: String,
    /// Skip this many errors (paging). Default 0.
    offset: Option<usize>,
    /// Page size, default 50, max 200.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct ReadArgs {
    tab: String,
    /// First row (1-based; 0 = header row, included before row 1). Default 1. With a view: position in the view.
    row: Option<usize>,
    /// Number of rows, default 50, max 500 (the page also ends early at ~100k characters; continue at next_row).
    rows: Option<usize>,
    /// First column (1-based). Default 1.
    col: Option<usize>,
    /// Number of columns, default 50, max 100. Cells are cut at 1000 characters.
    cols: Option<usize>,
    /// View id from filter/sort.
    view: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct FindArgs {
    tab: String,
    /// Regular expression (Rust regex syntax).
    pattern: String,
    /// Restrict to one column (name or 1-based number).
    column: Option<String>,
    ignore_case: Option<bool>,
    view: Option<String>,
    offset: Option<usize>,
    /// Default 50, max 200.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct FilterArgs {
    tab: String,
    /// Regular expression.
    pattern: String,
    column: Option<String>,
    ignore_case: Option<bool>,
    /// Keep the rows that do NOT match.
    invert: Option<bool>,
    /// Refine an earlier view instead of the whole table.
    view: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct SortArgs {
    tab: String,
    column: String,
    /// text (default), numeric (non-numbers last) or natural (f2 < f10).
    kind: Option<SortKind>,
    desc: Option<bool>,
    view: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct StatsArgs {
    tab: String,
    /// Columns (name or number); default all (max 100).
    columns: Option<Vec<String>>,
}
#[derive(Deserialize, JsonSchema)]
struct SqlArgs {
    /// A single read-only SELECT / WITH statement. Open files are tables named by tab id ("t1") and by file name without extension. All columns are VARCHAR (cast in SQL).
    sql: String,
    offset: Option<usize>,
    /// Default 50, max 500.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct DiffArgs {
    /// Give exactly one of a_tab / a_path, and one of b_tab / b_path.
    a_tab: Option<String>,
    a_path: Option<String>,
    b_tab: Option<String>,
    b_path: Option<String>,
    /// Column that identifies a row (unique in both files). Default: rows are compared by position. Columns are matched by name.
    key: Option<String>,
    offset: Option<usize>,
    /// Default 50, max 200.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct ProposeArgs {
    tab: String,
    /// Edits applied in order (max 10000). Row/column numbers refer to the table as it is after the previous edits. Row 0 = header.
    edits: Vec<Edit>,
}
#[derive(Deserialize, JsonSchema)]
struct ApplyArgs {
    tab: String,
    /// The approval_id returned by propose_edits (single-use; dies if the table changes first).
    approval_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct RepairArgs {
    tab: String,
    /// Error class to repair. No automatic repair exists for encoding errors or unterminated quotes.
    class: RepairClass,
    /// For mixed_line_endings: "lf" or "crlf" (a choice, never guessed).
    eol: Option<String>,
    /// Omit to PREVIEW (returns a proposal, nothing changes). Pass the approval_id from the preview to apply it.
    approval_id: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct SaveAsArgs {
    tab: String,
    /// Destination: next to an opened file or under an allowed directory.
    path: String,
    /// Replace an existing file (default false).
    overwrite: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
struct ExportArgs {
    tab: String,
    path: String,
    format: ExportFormat,
    overwrite: Option<bool>,
    /// Export only the rows of this view (filter/sort result), header included.
    view: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CloseArgs { tab: String, /// Drop unsaved changes (default false: refused while the tab is dirty).
    discard: Option<bool> }
#[derive(Deserialize, JsonSchema)]
struct TypeErrorsArgs {
    tab: String, column: String,
    /// int, float, bool, date or datetime.
    #[serde(rename = "type")] ty: String,
    /// Decimal separator (default "."), e.g. "," for French numbers.
    decimal: Option<String>,
    /// Thousands separator (default none), e.g. " " or ".".
    thousands: Option<String>,
    /// auto (default), iso, dmy, mdy, or a strftime subset like "%d.%m.%Y".
    date_format: Option<String>,
    /// Default 50, max 200.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct DistinctArgs { tab: String, column: String, /// Default 100, max 1000: more distinct values than this sets overflow.
    limit: Option<usize> }
#[derive(Deserialize, JsonSchema)]
struct UniqueArgs { tab: String, /// One column, or several for a composite key.
    columns: Vec<String>, /// Examples listed, default 20, max 200.
    limit: Option<usize> }
#[derive(Deserialize, JsonSchema)]
struct GroupByArgs {
    tab: String,
    /// Grouping columns (name or number).
    keys: Vec<String>,
    /// Aggregates: {func: count|sum|avg|min|max, column}. count may omit the column.
    aggs: Vec<AggSpec>,
    offset: Option<usize>, /// Default 50, max 500.
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct PivotArgs {
    tab: String,
    /// Columns kept as rows.
    rows: Vec<String>,
    /// Column whose distinct values become new columns.
    pivot: String,
    agg: AggFunc,
    /// Column aggregated in each cell.
    value: String,
    offset: Option<usize>, limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct JoinArgs {
    a_tab: String, b_tab: String,
    /// Key columns (names present in both tabs).
    keys: Vec<String>,
    /// inner (default), left or full.
    kind: Option<JoinKind>,
    offset: Option<usize>, limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct PagedTabArgs { tab: String, offset: Option<usize>, limit: Option<usize> }
#[derive(Deserialize, JsonSchema)]
struct ExportQueryArgs {
    /// A single SELECT / WITH statement (tabs are tables named by tab id).
    sql: String, path: String,
    format: ExportFormat,
    overwrite: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct SetColSettingsArgs {
    tab: String, column: String,
    /// int, float, bool, date, datetime or text; "" clears the override (back to inferred). Omit to leave it unchanged.
    #[serde(rename = "type")] ty: Option<String>,
    decimal: Option<String>, thousands: Option<String>, date_format: Option<String>,
    /// Flag the column as part of the unique key (check_unique with no columns checks the flagged ones).
    unique_key: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
struct SetViewArgs {
    tab: String,
    /// Number of frozen (non-scrolling) columns among the visible ones.
    frozen: Option<usize>,
    /// Hidden columns (names). Replaces the previous list; [] shows all.
    hidden: Option<Vec<String>>,
    /// Visible columns in display order (names).
    order: Option<Vec<String>>,
    /// Named groups of columns [{name, columns}]. Replaces the previous list.
    groups: Option<Vec<GroupInfo>>,
}
#[derive(Deserialize, JsonSchema)]
struct CompleteCellArgs { tab: String, column: String, /// Text typed so far.
    prefix: Option<String>, /// Default 8, max 50.
    limit: Option<usize> }
#[derive(Deserialize, JsonSchema)]
struct CompleteSqlArgs { sql: String, /// Byte offset of the cursor (default: end of the text).
    cursor: Option<usize>, limit: Option<usize> }
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)] // an old client sending the removed `vim` setting gets "unknown field `vim`"
struct SetSettingsArgs {
    /// dark or light.
    theme: Option<String>,
    /// Interface language: en (default) or fr.
    lang: Option<String>,
    /// Key bindings: key spec (e.g. "mod+shift+d") -> action name (see get_settings.actions). Merged over the current bindings.
    keys: Option<std::collections::BTreeMap<String, String>>,
}

// ------------------------------------------------------------------ tools
#[tool_router]
impl CsvServer {
    #[tool(description = "List open tabs: id, file, rows (data rows), columns, mode (STRICT/LENIENT), error count, read_only, dirty, and agent_write (whether the user enabled agent edits for the tab).",
        annotations(read_only_hint = true, idempotent_hint = true))]
    async fn list_tabs(&self) -> Result<CallToolResult, ErrorData> { self.call(Command::ListTabs).await }

    #[tool(description = "Open a CSV/TSV file in a new tab (only files the user opened or allowed). STRICT by default: a file with errors opens read-only; nothing is fixed silently. Returns the tab (already_open=true if it was open).",
        annotations(read_only_hint = true, idempotent_hint = true))]
    async fn open_file(&self, Parameters(a): Parameters<OpenArgs>) -> Result<CallToolResult, ErrorData> {
        let spec = OpenSpec { delimiter: a.delimiter, sniff: a.sniff.unwrap_or(false), header: a.header, encoding: a.encoding, allow: a.allow.unwrap_or_default() };
        self.call(Command::OpenFile { path: a.path, spec }).await
    }

    #[tool(description = "Dialect (delimiter, quote, encoding, line ending, header), mode, row/column counts, column names and inferred types, undo/redo availability.",
        annotations(read_only_hint = true, idempotent_hint = true))]
    async fn file_info(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::FileInfo { tab: a.tab }).await }

    #[tool(description = "Strict validation errors, paged: LINE:COL (1-based), byte offset, class (stray_quote, unterminated_quote, text_after_quote, mixed_line_endings, invalid_utf8, encoding_mismatch, utf16_bom, ragged, duplicate_header, empty_header) and message.",
        annotations(read_only_hint = true, idempotent_hint = true))]
    async fn validate(&self, Parameters(a): Parameters<ValidateArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Validate { tab: a.tab, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await
    }

    #[tool(description = "Read a window of rows and columns (never the whole file). Rows are numbered from 1 (row 0 = header). Capped at 500 rows x 100 columns and ~100k characters; follow next_row to continue. Pass a view to read a filtered/sorted order.",
        annotations(read_only_hint = true, idempotent_hint = true))]
    async fn read_range(&self, Parameters(a): Parameters<ReadArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::ReadRange { tab: a.tab, view: a.view, row: a.row.unwrap_or(1), rows: a.rows.unwrap_or(0), col: a.col.unwrap_or(1), cols: a.cols.unwrap_or(0) }).await
    }

    #[tool(description = "Regex search over cells (row, column, text), paged. Non-destructive.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn find(&self, Parameters(a): Parameters<FindArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Find { tab: a.tab, pattern: a.pattern, column: a.column, ignore_case: a.ignore_case.unwrap_or(false), view: a.view, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await
    }

    #[tool(description = "Non-destructive filter: returns a view id and its row count (the file is untouched). Read it with read_range(view=...). A view dies when the table is edited.",
        annotations(read_only_hint = true))]
    async fn filter(&self, Parameters(a): Parameters<FilterArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Filter { tab: a.tab, pattern: a.pattern, column: a.column, ignore_case: a.ignore_case.unwrap_or(false), invert: a.invert.unwrap_or(false), view: a.view }).await
    }

    #[tool(description = "Non-destructive sort: returns a view id (stable sort; the file keeps its order). Can refine a filter view.", annotations(read_only_hint = true))]
    async fn sort(&self, Parameters(a): Parameters<SortArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Sort { tab: a.tab, column: a.column, kind: a.kind.unwrap_or(SortKind::Text), desc: a.desc.unwrap_or(false), view: a.view }).await
    }

    #[tool(description = "Per-column statistics: type, count, empty, distinct, min, max, mean. Needs a table without strict errors.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn column_stats(&self, Parameters(a): Parameters<StatsArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::ColumnStats { tab: a.tab, columns: a.columns.unwrap_or_default() }).await
    }

    #[tool(description = "Read-only SQL (DuckDB) over the open tabs; a single SELECT/WITH. Paged, max 500 rows. Only available when quoin-mcp was built with the `sql` feature.", annotations(read_only_hint = true))]
    async fn sql_query(&self, Parameters(a): Parameters<SqlArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::SqlQuery { sql: a.sql, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await
    }

    #[tool(description = "Cell-level diff of two files (open tabs or allowed paths), columns matched by name, rows by position or by a key column. Paged.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn diff_files(&self, Parameters(a): Parameters<DiffArgs>) -> Result<CallToolResult, ErrorData> {
        let src = |t: Option<String>, p: Option<String>, side: &str| -> Result<Source, ErrorData> {
            match (t, p) { (Some(t), None) => Ok(Source::Tab(t)), (None, Some(p)) => Ok(Source::Path(p)), _ => Err(ErrorData::invalid_params(format!("give exactly one of {side}_tab / {side}_path"), None)) }
        };
        let (sa, sb) = (src(a.a_tab, a.a_path, "a")?, src(a.b_tab, a.b_path, "b")?);
        self.call(Command::DiffFiles { a: sa, b: sb, key: a.key, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await
    }

    #[tool(description = "[WRITE: disabled unless the user enabled agent writes for the tab] Preview edits (set_cell, set_block, fill (\"\" clears), insert_row, delete_row, duplicate_row, move_row, insert_column, delete_column, duplicate_column, move_column, set_header, set_dialect, set_encoding, set_eol, replace (regex)). Changes NOTHING: returns before/after and an approval_id for apply_edits.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn propose_edits(&self, Parameters(a): Parameters<ProposeArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::ProposeEdits { tab: a.tab, edits: a.edits }).await }

    #[tool(description = "[WRITE: disabled by default] Apply a proposal by approval_id as ONE undo step (visible in the GUI history, undoable). Does not save to disk.",
        annotations(read_only_hint = false, destructive_hint = true))]
    async fn apply_edits(&self, Parameters(a): Parameters<ApplyArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::ApplyEdits { tab: a.tab, approval_id: a.approval_id }).await }

    #[tool(description = "[WRITE: disabled by default] Undo the last step (including a user's).", annotations(read_only_hint = false, destructive_hint = true))]
    async fn undo(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::Undo { tab: a.tab }).await }

    #[tool(description = "[WRITE: disabled by default] Redo the last undone step.", annotations(read_only_hint = false, destructive_hint = true))]
    async fn redo(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::Redo { tab: a.tab }).await }

    #[tool(description = "[WRITE: disabled by default] Repair strict errors of one class (ragged, mixed_line_endings, stray_quote, header). Without approval_id: PREVIEW only (before/after per cell, errors remaining). With the approval_id: apply as one undo step. Never accepts lossy/encoding errors.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn repair(&self, Parameters(a): Parameters<RepairArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Repair { tab: a.tab, class: a.class, eol: a.eol, approval_id: a.approval_id }).await
    }

    #[tool(description = "[WRITE: disabled by default] Save the tab to its file (atomic, byte-exact for untouched cells). REFUSED while strict errors remain.", annotations(read_only_hint = false, destructive_hint = true))]
    async fn save(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::Save { tab: a.tab }).await }

    #[tool(description = "[WRITE: disabled by default] Save under a new path (refused while strict errors remain; no overwrite unless overwrite=true).", annotations(read_only_hint = false, destructive_hint = false))]
    async fn save_as(&self, Parameters(a): Parameters<SaveAsArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::SaveAs { tab: a.tab, path: a.path, overwrite: a.overwrite.unwrap_or(false) }).await
    }

    #[tool(description = "[WRITE: disabled by default] Export to csv, tsv, json (array of string-valued objects), jsonl, markdown, sql_insert (INSERT script named after the file), xlsx or parquet (needs the sql build), optionally only a view (not for parquet). Refused while strict errors remain; no overwrite unless overwrite=true.",
        annotations(read_only_hint = false, destructive_hint = false))]
    async fn export(&self, Parameters(a): Parameters<ExportArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::Export { tab: a.tab, path: a.path, format: a.format, overwrite: a.overwrite.unwrap_or(false), view: a.view }).await
    }

    #[tool(description = "Events since the last poll: tab_opened, agent_edit / undo / redo / saved / exported, and external_change (the file changed on disk after it was opened: save will then refuse with `conflict`). Draining: each event is returned once.", annotations(read_only_hint = true))]
    async fn poll_events(&self) -> Result<CallToolResult, ErrorData> { self.call(Command::PollEvents).await }

    #[tool(description = "[WRITE: disabled by default] Close a tab (refused while it has unsaved changes unless discard=true). Returns the remaining tabs.", annotations(read_only_hint = false, destructive_hint = true))]
    async fn close_tab(&self, Parameters(a): Parameters<CloseArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::CloseTab { tab: a.tab, discard: a.discard.unwrap_or(false) }).await }

    #[tool(description = "Cells of a column that do not parse as the given type (int, float, bool, date, datetime), with locale overrides (decimal, thousands, date_format). Total count plus the first rows (LINE-numbered data rows). Streamed: safe on huge files.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn type_errors(&self, Parameters(a): Parameters<TypeErrorsArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::TypeErrors { tab: a.tab, column: a.column, spec: TypeArg { ty: Some(a.ty), decimal: a.decimal, thousands: a.thousands, date_format: a.date_format }, limit: a.limit.unwrap_or(0) }).await
    }

    #[tool(description = "Distinct values of a column with counts (most frequent first); overflow=true when there are more than `limit`.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn distinct_values(&self, Parameters(a): Parameters<DistinctArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::DistinctValues { tab: a.tab, column: a.column, limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "Is a column (or a combination of columns) a unique key? Returns duplicate row count, empty keys (an empty key is not a key) and the first duplicate pairs (first row, repeating row).", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn check_unique(&self, Parameters(a): Parameters<UniqueArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::CheckUnique { tab: a.tab, columns: a.columns, limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "GROUP BY with count/sum/avg/min/max (DuckDB; needs the `sql` build). Paged result table.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn group_by(&self, Parameters(a): Parameters<GroupByArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::GroupBy { tab: a.tab, keys: a.keys, aggs: a.aggs, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "Pivot table: distinct values of `pivot` become columns, `value` is aggregated (DuckDB; needs the `sql` build).", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn pivot(&self, Parameters(a): Parameters<PivotArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::Pivot { tab: a.tab, rows: a.rows, pivot: a.pivot, agg: a.agg, value: a.value, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "Join two open tabs on key columns: inner, left or full (DuckDB; needs the `sql` build).", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn join(&self, Parameters(a): Parameters<JoinArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::Join { a_tab: a.a_tab, b_tab: a.b_tab, keys: a.keys, kind: a.kind.unwrap_or_default(), offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "Summary statistics of every column computed by DuckDB (needs the `sql` build). For a bounded streamed scan without DuckDB use column_stats.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn table_stats(&self, Parameters(a): Parameters<PagedTabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::TableStats { tab: a.tab, offset: a.offset.unwrap_or(0), limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "[WRITE: disabled by default] Run a SELECT (DuckDB, `sql` build) and write the result to csv, tsv, json, jsonl, markdown, sql_insert, xlsx or parquet. No overwrite unless overwrite=true.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn export_query(&self, Parameters(a): Parameters<ExportQueryArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::ExportQuery { sql: a.sql, path: a.path, format: a.format, overwrite: a.overwrite.unwrap_or(false) }).await }

    #[tool(description = "Per-column settings of the tab: type override (type, decimal, thousands, date_format) and unique-key flag. Stored in the `<file>.quoin.json` sidecar next to the CSV (shared with the GUI): they feed type_errors, column_stats and check_unique.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn column_settings(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::ColumnSettings { tab: a.tab }).await }

    #[tool(description = "[WRITE: disabled by default] Set or clear a column's type override and locale (decimal / thousands separators, date format) and its unique-key flag. Writes the sidecar file only; the CSV's bytes are never touched.", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true))]
    async fn set_column_settings(&self, Parameters(a): Parameters<SetColSettingsArgs>) -> Result<CallToolResult, ErrorData> {
        self.call(Command::SetColumnSettings { tab: a.tab, column: a.column, spec: TypeArg { ty: a.ty, decimal: a.decimal, thousands: a.thousands, date_format: a.date_format }, unique_key: a.unique_key }).await
    }

    #[tool(description = "Grid view state of a tab: frozen column count, hidden columns, display order. In attached mode it is what the user sees in the GUI.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn view_state(&self, Parameters(a): Parameters<TabArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::ViewState { tab: a.tab }).await }

    #[tool(description = "[WRITE: disabled by default] Set frozen columns, hidden columns and/or display order (display only: the CSV is never changed; stored in the `<file>.quoin.json` sidecar, which the GUI reads too).", annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true))]
    async fn set_view_state(&self, Parameters(a): Parameters<SetViewArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::SetViewState { tab: a.tab, frozen: a.frozen, hidden: a.hidden, order: a.order, groups: a.groups }).await }

    #[tool(description = "Cell-value completion for a column: values already present that start with `prefix`, most frequent first (sampled on the first 50 000 rows; empty with a note for mostly-distinct columns).", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn complete_cell(&self, Parameters(a): Parameters<CompleteCellArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::CompleteCell { tab: a.tab, column: a.column, prefix: a.prefix.unwrap_or_default(), limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "SQL completion at a cursor offset over the open tabs (tables, columns, DuckDB functions, keywords). Needs the `sql` build.", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn complete_sql(&self, Parameters(a): Parameters<CompleteSqlArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::CompleteSql { sql: a.sql, cursor: a.cursor, limit: a.limit.unwrap_or(0) }).await }

    #[tool(description = "The GUI's app settings: theme, interface language (en|fr), key bindings and the list of bindable actions. Attached mode only (headless answers unsupported).", annotations(read_only_hint = true, idempotent_hint = true))]
    async fn get_settings(&self) -> Result<CallToolResult, ErrorData> { self.call(Command::GetSettings).await }

    #[tool(description = "[WRITE] Change the GUI's theme, interface language (en|fr) and/or key bindings (the GUI asks the user before it writes its config file). Attached mode only.", annotations(read_only_hint = false, destructive_hint = false))]
    async fn set_settings(&self, Parameters(a): Parameters<SetSettingsArgs>) -> Result<CallToolResult, ErrorData> { self.call(Command::SetSettings { theme: a.theme, lang: a.lang, keys: a.keys, vim_removed: () }).await }
}

// ------------------------------------------------------------------ resources: schema + error list per tab
#[tool_handler(router = self.tool_router)]
impl ServerHandler for CsvServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new("quoin-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(&self, _r: Option<PaginatedRequestParams>, _c: RequestContext<RoleServer>) -> Result<ListResourcesResult, ErrorData> {
        let tabs = match self.run(Command::ListTabs).await { Ok(Reply::Tabs { tabs }) => tabs, _ => vec![] };
        let mut out = vec![];
        for t in tabs {
            out.push(Resource::new(mcp_uri(&t.id, "schema"), format!("{} schema", t.name)).with_description("Dialect, mode, columns and inferred types (JSON)").with_mime_type("application/json"));
            out.push(Resource::new(mcp_uri(&t.id, "errors"), format!("{} errors", t.name)).with_description("First page of strict validation errors with LINE:COL (JSON; use validate to page)").with_mime_type("application/json"));
        }
        Ok(ListResourcesResult::with_all_items(out))
    }

    async fn read_resource(&self, r: ReadResourceRequestParams, _c: RequestContext<RoleServer>) -> Result<ReadResourceResponse, ErrorData> {
        let bad = || ErrorData::resource_not_found(format!("unknown resource {}", r.uri), None);
        let rest = r.uri.strip_prefix("quoin://tab/").ok_or_else(bad)?;
        let (tab, what) = rest.split_once('/').ok_or_else(bad)?;
        let cmd = match what {
            "schema" => Command::FileInfo { tab: tab.into() },
            "errors" => Command::Validate { tab: tab.into(), offset: 0, limit: 50 },
            _ => return Err(bad()),
        };
        let reply = self.run(cmd).await.map_err(|e| ErrorData::invalid_params(e.message(), None))?;
        let text = serde_json::to_string(&reply).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        Ok(ReadResourceResult::new(vec![ResourceContents::text(text, r.uri.clone()).with_mime_type("application/json")]).into())
    }
}
