//! Wire messages. Conventions: all row/column numbers are 1-based; row 0 is the header row (when the file has one);
//! a column is given by header name or by 1-based number ("3"). Every list is paged and capped (see `limits`).
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

pub mod limits {
    pub const MAX_ROWS: usize = 500;
    pub const DEFAULT_ROWS: usize = 50;
    pub const MAX_COLS: usize = 100;
    pub const DEFAULT_COLS: usize = 50;
    pub const MAX_CELL_CHARS: usize = 1000;
    pub const MAX_ERRORS: usize = 200;
    pub const MAX_MATCHES: usize = 200;
    pub const MAX_SQL_ROWS: usize = 500;
    pub const MAX_DIFF: usize = 200;
    pub const MAX_CHANGES: usize = 100;
    pub const MAX_EDITS: usize = 10_000;
    pub const MAX_LINE_BYTES: usize = 8 << 20;
    /// Clamp a requested page size: 0 = default.
    pub fn page(req: usize, default: usize, max: usize) -> usize { if req == 0 { default } else { req.min(max) } }
}

pub type TabId = String;

// ---------------------------------------------------------------- handshake (first line each way)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello { pub token: String, pub protocol: u32, pub client: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloReply { pub ok: bool, pub protocol: u32, pub server: String, pub message: Option<String> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request { pub id: u64, pub command: Command }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response { pub id: u64, pub result: Result<Reply, ControlError> }

// ---------------------------------------------------------------- commands
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct OpenSpec {
    /// Single character, or "tab". Strict mode never guesses: without it (and without `sniff`) a file whose extension is not .csv/.tsv is refused.
    #[serde(default)] pub delimiter: Option<String>,
    /// Accept the sniffed delimiter (a conscious choice).
    #[serde(default)] pub sniff: bool,
    /// Default true.
    #[serde(default)] pub header: Option<bool>,
    /// "utf-16le" | "utf-16be" to read a UTF-16 file explicitly.
    #[serde(default)] pub encoding: Option<String>,
    /// Lenient features to allow (strict by default): ragged, stray-quotes, text-after-quote, unterminated, mixed-eol, lossy-utf8, encoding-mismatch, header-names.
    #[serde(default)] pub allow: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SortKind { Text, Numeric, Natural }

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    /// Set one cell. `row` 0 = header.
    SetCell { row: usize, column: String, value: String },
    /// Insert an empty row before data row `at` (at = rows+1 appends); `values` fills it from column 1.
    InsertRow { at: usize, #[serde(default)] values: Vec<String> },
    DeleteRow { row: usize },
    /// Insert an empty column before 1-based column `at`.
    InsertColumn { at: usize, #[serde(default)] name: Option<String> },
    DeleteColumn { column: String },
    /// Paste a rectangle: `values[i][j]` goes to row `row + i`, column `column + j` (one undo step, like a GUI paste).
    SetBlock { row: usize, column: String, values: Vec<Vec<String>> },
    /// Fill the rectangle row..=row_end x column..=column_end with one value ("" clears the cells, like the Delete key).
    Fill { row: usize, #[serde(default)] row_end: Option<usize>, column: String, #[serde(default)] column_end: Option<String>, value: String },
    /// Insert a copy of data row `row` right after it.
    DuplicateRow { row: usize },
    /// Move data row `row` so that it becomes data row `to`.
    MoveRow { row: usize, to: usize },
    /// Insert a copy of the column right after it (same header text).
    DuplicateColumn { column: String },
    /// Move the column so that it becomes column number `to` (1-based).
    MoveColumn { column: String, to: usize },
    /// Does the first row hold column names? (the GUI's header switch)
    SetHeader { on: bool },
    /// Re-serialize with another dialect. Only the fields given change. `quote`: one character, or "none" for no quoting (TSV).
    SetDialect { #[serde(default)] delimiter: Option<String>, #[serde(default)] quote: Option<String>, #[serde(default)] always_quote: Option<bool> },
    /// "utf-8", "utf-8-bom", "utf-16le" or "utf-16be".
    SetEncoding { encoding: String },
    /// Rewrite every line ending: "lf", "crlf" or "cr".
    SetEol { eol: String },
    /// Regex find and replace (`$1` groups) in every cell, or in one column: ONE undo step. Preview first, like any edit.
    Replace { pattern: String, replacement: String, #[serde(default)] column: Option<String>, #[serde(default)] ignore_case: bool },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RepairClass {
    /// Pad short rows with empty cells (never drops data).
    Ragged,
    /// Rewrite line endings to `eol` ("lf" or "crlf").
    MixedLineEndings,
    /// Re-serialize cells with stray quotes / text after a closing quote, keeping their parsed value.
    StrayQuote,
    /// Rename empty / duplicate header names (colN, name_2).
    Header,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// An open tab id (e.g. "t1").
    Tab(TabId),
    /// A file path (must be allowed).
    Path(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    ListTabs,
    OpenFile { path: String, #[serde(default)] spec: OpenSpec },
    FileInfo { tab: TabId },
    Validate { tab: TabId, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    ReadRange { tab: TabId, #[serde(default)] view: Option<String>, row: usize, #[serde(default)] rows: usize, #[serde(default)] col: usize, #[serde(default)] cols: usize },
    Find { tab: TabId, pattern: String, #[serde(default)] column: Option<String>, #[serde(default)] ignore_case: bool, #[serde(default)] view: Option<String>, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    Filter { tab: TabId, pattern: String, #[serde(default)] column: Option<String>, #[serde(default)] ignore_case: bool, #[serde(default)] invert: bool, #[serde(default)] view: Option<String> },
    Sort { tab: TabId, column: String, #[serde(default = "default_kind")] kind: SortKind, #[serde(default)] desc: bool, #[serde(default)] view: Option<String> },
    ColumnStats { tab: TabId, #[serde(default)] columns: Vec<String> },
    SqlQuery { sql: String, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    DiffFiles { a: Source, b: Source, #[serde(default)] key: Option<String>, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    ProposeEdits { tab: TabId, edits: Vec<Edit> },
    ApplyEdits { tab: TabId, approval_id: String },
    Undo { tab: TabId },
    Redo { tab: TabId },
    /// Without `approval_id`: preview (returns a proposal). With it: apply that proposal.
    Repair { tab: TabId, class: RepairClass, #[serde(default)] eol: Option<String>, #[serde(default)] approval_id: Option<String> },
    Save { tab: TabId },
    SaveAs { tab: TabId, path: String, #[serde(default)] overwrite: bool },
    Export { tab: TabId, path: String, format: ExportFormat, #[serde(default)] overwrite: bool, #[serde(default)] view: Option<String> },
    PollEvents,
    /// Close a tab (refused while it has unsaved changes unless `discard`).
    CloseTab { tab: TabId, #[serde(default)] discard: bool },
    /// Cells of a column that do not parse as the given type (with decimal / thousands / date format overrides).
    TypeErrors { tab: TabId, column: String, #[serde(flatten)] spec: TypeArg, #[serde(default)] limit: usize },
    /// Distinct values of a column with counts (most frequent first), or `overflow` when there are too many.
    DistinctValues { tab: TabId, column: String, #[serde(default)] limit: usize },
    /// Is the column (or the combination of columns) unique? Lists the first duplicate rows.
    CheckUnique { tab: TabId, columns: Vec<String>, #[serde(default)] limit: usize },
    /// DuckDB (feature `sql`): GROUP BY keys with aggregates.
    GroupBy { tab: TabId, keys: Vec<String>, aggs: Vec<AggSpec>, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    /// DuckDB (feature `sql`): pivot `pivot` values into columns, aggregating `value`.
    Pivot { tab: TabId, rows: Vec<String>, pivot: String, agg: AggFunc, value: String, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    /// DuckDB (feature `sql`): join two tabs on key columns present in both.
    Join { a_tab: TabId, b_tab: TabId, keys: Vec<String>, #[serde(default)] kind: JoinKind, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    /// DuckDB (feature `sql`): per-column summary statistics of a tab.
    TableStats { tab: TabId, #[serde(default)] offset: usize, #[serde(default)] limit: usize },
    /// Per-column settings of a tab: type override (with locale / date format) and unique-key flag.
    ColumnSettings { tab: TabId },
    /// Set (or clear: `type` = "") a column's type override, and/or flag it as part of the unique key. Session settings of the tab.
    SetColumnSettings { tab: TabId, column: String, #[serde(flatten)] spec: TypeArg, #[serde(default)] unique_key: Option<bool> },
    /// Grid view state: frozen column count, hidden columns, display order. Display only: the table is never changed.
    ViewState { tab: TabId },
    SetViewState { tab: TabId, #[serde(default)] frozen: Option<usize>, #[serde(default)] hidden: Option<Vec<String>>, #[serde(default)] order: Option<Vec<String>>, #[serde(default)] groups: Option<Vec<GroupInfo>> },
    /// Cell-value completion for a column: values already present, most frequent first (sampled on the first 50 000 rows).
    CompleteCell { tab: TabId, column: String, #[serde(default)] prefix: String, #[serde(default)] limit: usize },
    /// SQL completion (tables, columns, functions, keywords) at a cursor offset; feature `sql`.
    CompleteSql { sql: String, #[serde(default)] cursor: Option<usize>, #[serde(default)] limit: usize },
    /// The GUI's app settings (theme, language, key bindings). Attached mode only: the GUI owns them.
    GetSettings,
    SetSettings { #[serde(default)] theme: Option<String>, /// Interface language: `en` or `fr`.
        #[serde(default)] lang: Option<String>, #[serde(default)] keys: Option<std::collections::BTreeMap<String, String>>,
        /// The Vim keys setting was removed: any `vim` field is rejected with "unknown setting" so an old client fails clearly.
        #[serde(rename = "vim", default, deserialize_with = "removed_vim", skip_serializing)] vim_removed: () },
    /// DuckDB (feature `sql`): run a SELECT and write the result to a file (csv, tsv, json, jsonl, markdown, xlsx, parquet).
    ExportQuery { sql: String, path: String, format: ExportFormat, #[serde(default)] overwrite: bool },
}
fn default_kind() -> SortKind { SortKind::Text }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat { Csv, Tsv, Json, Jsonl, Markdown, SqlInsert, Xlsx, Parquet }

/// A column type override for checks: type name plus number locale / date format (like the GUI's column type dialog).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct TypeArg {
    /// int, float, bool, date, datetime or text. Empty = infer.
    #[serde(default, rename = "type")] pub ty: Option<String>,
    /// Decimal separator character (default ".").
    #[serde(default)] pub decimal: Option<String>,
    /// Thousands separator character (default none).
    #[serde(default)] pub thousands: Option<String>,
    /// auto (default), iso, dmy, mdy, or a strftime subset such as "%d.%m.%Y".
    #[serde(default)] pub date_format: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AggSpec { pub func: AggFunc, /// Column to aggregate (count may omit it to count rows).
    #[serde(default)] pub column: Option<String> }
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AggFunc { Count, Sum, Avg, Min, Max, CountDistinct, Median, Stddev, /** first non-empty text in file order */ First, /** last non-empty text in file order */ Last }
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JoinKind { #[default] Inner, Left, Full }

impl Command {
    /// Commands that change the table or the disk: disabled until the user enables agent writes for the tab.
    pub fn is_write(&self) -> bool {
        matches!(self, Command::ProposeEdits { .. } | Command::ApplyEdits { .. } | Command::Undo { .. } | Command::Redo { .. }
            | Command::Repair { .. } | Command::Save { .. } | Command::SaveAs { .. } | Command::Export { .. } | Command::CloseTab { .. } | Command::ExportQuery { .. } | Command::SetColumnSettings { .. } | Command::SetViewState { .. } | Command::SetSettings { .. })
    }
    pub fn name(&self) -> &'static str {
        match self {
            Command::ListTabs => "list_tabs", Command::OpenFile { .. } => "open_file", Command::FileInfo { .. } => "file_info", Command::Validate { .. } => "validate",
            Command::ReadRange { .. } => "read_range", Command::Find { .. } => "find", Command::Filter { .. } => "filter", Command::Sort { .. } => "sort",
            Command::ColumnStats { .. } => "column_stats", Command::SqlQuery { .. } => "sql_query", Command::DiffFiles { .. } => "diff_files",
            Command::ProposeEdits { .. } => "propose_edits", Command::ApplyEdits { .. } => "apply_edits", Command::Undo { .. } => "undo", Command::Redo { .. } => "redo",
            Command::Repair { .. } => "repair", Command::Save { .. } => "save", Command::SaveAs { .. } => "save_as", Command::Export { .. } => "export", Command::PollEvents => "poll_events",
            Command::CloseTab { .. } => "close_tab", Command::TypeErrors { .. } => "type_errors", Command::DistinctValues { .. } => "distinct_values", Command::CheckUnique { .. } => "check_unique",
            Command::GroupBy { .. } => "group_by", Command::Pivot { .. } => "pivot", Command::Join { .. } => "join", Command::TableStats { .. } => "table_stats", Command::ExportQuery { .. } => "export_query",
            Command::ColumnSettings { .. } => "column_settings", Command::SetColumnSettings { .. } => "set_column_settings", Command::ViewState { .. } => "view_state", Command::SetViewState { .. } => "set_view_state",
            Command::CompleteCell { .. } => "complete_cell", Command::CompleteSql { .. } => "complete_sql", Command::GetSettings => "get_settings", Command::SetSettings { .. } => "set_settings",
        }
    }
}

// ---------------------------------------------------------------- replies
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Tabs { tabs: Vec<TabInfo> },
    Opened { tab: TabInfo, already_open: bool },
    Info(FileInfo),
    Errors(ErrorPage),
    Range(RangePage),
    Matches(MatchPage),
    View(ViewInfo),
    Stats { tab: TabId, columns: Vec<ColStat> },
    Sql(SqlPage),
    Diff(DiffPage),
    Proposal(Proposal),
    Applied(Applied),
    History { tab: TabId, changed: bool, can_undo: bool, can_redo: bool, dirty: bool, errors: usize },
    Saved { tab: TabId, path: String, bytes: u64 },
    Exported { path: String, bytes: u64, rows: usize, format: ExportFormat },
    Events { events: Vec<Event> },
    TypeErrors(TypeErrorPage),
    Distinct(DistinctPage),
    Unique(UniquePage),
    ColumnSettings(ColumnSettingsPage),
    ViewState(ViewStatePage),
    Completions(CompletionPage),
    Settings(SettingsPage),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColSetting { pub index: usize, pub name: String, pub type_override: Option<TypeArg>, pub unique_key: bool }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnSettingsPage { pub tab: TabId, pub columns: Vec<ColSetting>, /// The sidecar file these settings live in (written by the set_* tools, next to the CSV), if the tab has a file.
    pub sidecar: Option<String>, /// Why the sidecar could not be read (the CSV opened anyway), if so.
    pub note: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewStatePage { pub tab: TabId, pub frozen: usize, pub hidden: Vec<String>, /// Visible columns in display order.
    pub order: Vec<String>, /// Named groups of columns (as in the sidecar).
    pub groups: Vec<GroupInfo>, pub sidecar: Option<String>, pub note: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupInfo { pub name: String, pub columns: Vec<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionItem { pub label: String, pub insert: String, pub kind: String, pub detail: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionPage { pub items: Vec<CompletionItem>, /// Byte range of the text an accepted item replaces (SQL).
    pub replace: Option<(usize, usize)>, pub note: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsPage { pub theme: String, /// Interface language: `en` or `fr`.
    pub lang: String, pub keys: std::collections::BTreeMap<String, String>, /// Every bindable action name.
    pub actions: Vec<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeErrorPage { pub tab: TabId, pub column: String, pub expected: String, pub total: usize, pub items: Vec<TypeErrorItem> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeErrorItem { pub row: usize, pub value: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistinctPage { pub tab: TabId, pub column: String, pub values: Vec<(String, usize)>, pub overflow: bool, pub empty: usize }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniquePage { pub tab: TabId, pub columns: Vec<String>, pub unique: bool, pub checked: usize, pub duplicate_rows: usize, pub empty_keys: usize, /// (first row with the key, repeating row), 1-based data rows.
    pub examples: Vec<(usize, usize)> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabInfo {
    pub id: TabId, pub path: Option<String>, pub name: String,
    /// Data rows (header excluded).
    pub rows: usize, pub cols: usize, pub mode: String, pub errors: usize, pub read_only: bool, pub dirty: bool,
    /// True when the user enabled agent writes for this tab.
    pub agent_write: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileInfo {
    pub tab: TabInfo, pub delimiter: String, pub quote: Option<String>, pub encoding: String, pub eol: String, pub header: bool,
    #[serde(default)] pub sniffed_delimiter: Option<String>,
    pub columns: Vec<ColumnInfo>, pub can_undo: bool, pub can_redo: bool, pub hint: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnInfo { pub index: usize, pub name: String, #[serde(rename = "type")] pub ty: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorItem { pub line: Option<usize>, pub col: Option<usize>, pub offset: Option<usize>, pub class: String, pub message: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorPage { pub tab: TabId, pub total: usize, pub offset: usize, pub items: Vec<ErrorItem>, pub next_offset: Option<usize>, pub note: Option<String> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RowOut { pub row: usize, pub cells: Vec<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RangePage {
    pub tab: TabId, pub view: Option<String>, pub col: usize, pub columns: Vec<String>, pub rows: Vec<RowOut>,
    /// Rows in the file (or in the view).
    pub total_rows: usize, pub total_cols: usize, pub next_row: Option<usize>, pub truncated_cells: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Match { pub row: usize, pub col: usize, pub column: String, pub text: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchPage { pub tab: TabId, pub total: usize, pub offset: usize, pub items: Vec<Match>, pub next_offset: Option<usize> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewInfo { pub tab: TabId, pub view: String, pub rows: usize, pub description: String, pub note: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColStat {
    pub index: usize, pub name: String, #[serde(rename = "type")] pub ty: String, pub count: usize, pub empty: usize, pub distinct: usize, pub distinct_capped: bool,
    pub min: Option<String>, pub max: Option<String>, pub mean: Option<f64>,
    #[serde(default)] pub median: Option<f64>, #[serde(default)] pub stddev: Option<f64>,
    /// True when the time budget ended the scan early: the numbers describe the first `scanned_pct` % of the rows (distinct is a HyperLogLog estimate when `distinct_capped`).
    #[serde(default)] pub approx: bool, #[serde(default)] pub scanned_pct: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlPage { pub columns: Vec<String>, pub rows: Vec<Vec<Option<String>>>, pub total: usize, pub offset: usize, pub next_offset: Option<usize> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffItem { pub kind: String, pub row_a: Option<usize>, pub row_b: Option<usize>, pub column: Option<String>, pub a: Option<String>, pub b: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffPage {
    pub rows_a: usize, pub rows_b: usize, pub columns_only_a: Vec<String>, pub columns_only_b: Vec<String>,
    pub changed_cells: usize, pub rows_only_a: usize, pub rows_only_b: usize, pub identical: bool,
    pub total_items: usize, pub offset: usize, pub items: Vec<DiffItem>, pub next_offset: Option<usize>, pub matched_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change { pub op: String, pub row: usize, pub column: Option<String>, pub before: Option<String>, pub after: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub approval_id: String, pub tab: TabId, pub kind: String, pub summary: String,
    pub total_changes: usize, pub changes: Vec<Change>, pub truncated: bool, pub note: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Applied { pub tab: TabId, pub changes: usize, pub undo_steps: usize, pub dirty: bool, pub errors_remaining: usize }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    TabOpened { tab: TabId },
    /// An agent edit (visible in the GUI history as `label`).
    AgentEdit { tab: TabId, label: String, changes: usize },
    AgentUndo { tab: TabId },
    AgentRedo { tab: TabId },
    AgentSaved { tab: TabId, path: String },
    AgentExported { path: String },
    /// The file changed on disk since it was opened / saved (once per change). Save is refused until the tab is reopened or saved with save_as overwrite.
    ExternalChange { tab: TabId },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ControlError {
    UnknownTab { tab: String },
    UnknownView { view: String },
    /// The table changed since the view / proposal was made.
    Stale { what: String },
    UnknownApproval { approval_id: String },
    /// Agent writes are off for this tab: the user enables them in the GUI (or `--allow-write` in headless mode).
    WriteDisabled { tab: Option<String>, command: String },
    PathDenied { path: String, hint: String },
    BadArgument { message: String },
    /// Strict errors remain: save/export refused.
    StrictErrors { count: usize },
    ReadOnly { count: usize },
    OpenFailed { message: String },
    Unsupported { message: String },
    Io { message: String },
    /// The user declined in the GUI.
    ApprovalDenied { message: String },
    Protocol { message: String },
    /// The file changed on disk after it was opened: saving would overwrite someone else's change.
    Conflict { message: String },
}

impl ControlError {
    pub fn code(&self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.get("code").and_then(|c| c.as_str().map(String::from))).unwrap_or_else(|| "error".into())
    }
    /// Actionable message for the agent.
    pub fn message(&self) -> String {
        use ControlError::*;
        match self {
            UnknownTab { tab } => format!("unknown tab '{tab}': call list_tabs, or open_file first"),
            UnknownView { view } => format!("unknown view '{view}': views are created by filter/sort and die when the table is edited"),
            Stale { what } => format!("{what} is stale: the table changed since it was made; recreate it"),
            UnknownApproval { approval_id } => format!("unknown approval id '{approval_id}': propose again (ids are single-use)"),
            WriteDisabled { tab, command } => format!("'{command}' is disabled{}: agent writes are off by default. The user enables them for the tab in the GUI, or starts quoin-mcp with --allow-write (headless). Reads stay available.", tab.as_ref().map(|t| format!(" for tab {t}")).unwrap_or_default()),
            PathDenied { path, hint } => format!("path '{path}' is not allowed: {hint}"),
            BadArgument { message } => message.clone(),
            StrictErrors { count } => format!("refused: {count} strict error(s) remain. Nothing was written. Use validate to list them, then repair (preview first)."),
            ReadOnly { count } => format!("the table is read-only while {count} strict error(s) remain: use validate, then repair (preview first)"),
            OpenFailed { message } | Unsupported { message } | Io { message } | ApprovalDenied { message } | Protocol { message } | Conflict { message } => message.clone(),
        }
    }
}
impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}: {}", self.code(), self.message()) }
}
impl std::error::Error for ControlError {}

fn removed_vim<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom("unknown setting `vim`: the Vim keys feature was removed (settings are `theme`, `lang` and `keys`)"))
}
