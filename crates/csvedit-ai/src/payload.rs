//! A `Payload` is EXACTLY what would leave the machine, as a value, built before any network call.
use crate::redact::{PlaceholderMap, RedactionPolicy, RedactionReport, Unmasked};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Task {
    NlToSql,
    ExplainQuery,
    ExplainError,
    RegexFromExamples,
    CleanColumn,
    Completion,
    DescribeFile,
    /// "Test the key": explicit user action, minimal payload.
    Ping,
}

impl Task {
    pub fn as_str(self) -> &'static str {
        match self {
            Task::NlToSql => "nl_to_sql",
            Task::ExplainQuery => "explain_query",
            Task::ExplainError => "explain_error",
            Task::RegexFromExamples => "regex_from_examples",
            Task::CleanColumn => "clean_column",
            Task::Completion => "completion",
            Task::DescribeFile => "describe_file",
            Task::Ping => "ping",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnMeta {
    pub name: String,
    pub ty: String,
}
impl ColumnMeta {
    pub fn new(name: &str, ty: &str) -> Self {
        Self { name: name.into(), ty: ty.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellRef {
    pub row: usize,
    pub column: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct PayloadBuilder {
    task: Task,
    system: String,
    columns: Vec<ColumnMeta>,
    rows: Vec<Vec<String>>,
    cells: Vec<CellRef>,
    blocks: Vec<(String, String)>,
    prompt: String,
    schema: Option<Value>,
    policy: RedactionPolicy,
}

impl PayloadBuilder {
    pub fn system(mut self, s: &str) -> Self {
        self.system = s.into();
        self
    }
    pub fn columns(mut self, c: Vec<ColumnMeta>) -> Self {
        self.columns = c;
        self
    }
    /// Rows aligned with `columns` (all columns, before exclusion).
    pub fn sample_rows(mut self, r: Vec<Vec<String>>) -> Self {
        self.rows = r;
        self
    }
    pub fn selected_cells(mut self, c: Vec<CellRef>) -> Self {
        self.cells = c;
        self
    }
    /// A labelled free-text block (a query, an error message...). Masked like everything else.
    pub fn block(mut self, label: &str, text: &str) -> Self {
        self.blocks.push((label.into(), text.into()));
        self
    }
    pub fn prompt(mut self, p: &str) -> Self {
        self.prompt = p.into();
        self
    }
    /// JSON schema the answer must follow (also leaves the machine, so it is part of the payload).
    pub fn response_schema(mut self, s: Value) -> Self {
        self.schema = Some(s);
        self
    }
    pub fn policy(mut self, p: RedactionPolicy) -> Self {
        self.policy = p;
        self
    }

    pub fn build(self) -> Payload {
        let pol = &self.policy;
        let mut map = PlaceholderMap::default();
        let mut report = RedactionReport { schema_only: pol.schema_only, ..Default::default() };
        let keep: Vec<usize> = (0..self.columns.len())
            .filter(|&i| !pol.is_excluded(&self.columns[i].name))
            .collect();
        report.excluded_columns = self
            .columns
            .iter()
            .filter(|c| pol.is_excluded(&c.name))
            .map(|c| c.name.clone())
            .collect();
        let mut user = String::new();
        user.push_str(&format!("## Task\n{}\n", self.task.as_str()));
        let mut n_rows = 0;
        let mut n_cells = 0;
        let mut kept_names: Vec<String> = vec![];
        if !self.columns.is_empty() {
            user.push_str("\n## Schema\n");
            for (i, c) in self.columns.iter().enumerate() {
                if pol.is_excluded(&c.name) {
                    // excluded: only a neutral name goes out, mapped back locally
                    user.push_str(&format!("{} ({})\n", map.add_column(i, &c.name), c.ty));
                } else {
                    let (n, rep) = pol.mask_text_numbered(&c.name, &mut map);
                    report.merge_masks(&rep);
                    user.push_str(&format!("{} ({})\n", n, c.ty));
                    kept_names.push(n);
                }
            }
        }
        if !pol.schema_only {
            let take = self.rows.len().min(pol.max_sample_rows);
            report.dropped_rows = self.rows.len() - take;
            if take > 0 && !keep.is_empty() {
                user.push_str(&format!("\n## Sample rows ({take}), columns: {}\n", kept_names.join(" | ")));
                for r in self.rows.iter().take(take) {
                    let cells: Vec<String> = keep
                        .iter()
                        .map(|&i| {
                            pol.clean_cell_numbered(r.get(i).map(String::as_str).unwrap_or(""), &mut report, &mut map)
                                .replace('\n', "\\n")
                        })
                        .collect();
                    user.push_str(&cells.join(" | "));
                    user.push('\n');
                    n_rows += 1;
                }
            }
            let cells: Vec<&CellRef> = self.cells.iter().filter(|c| !pol.is_excluded(&c.column)).collect();
            if !cells.is_empty() {
                user.push_str("\n## Selected cells\n");
                for c in cells {
                    let v = pol.clean_cell_numbered(&c.value, &mut report, &mut map).replace('\n', "\\n");
                    user.push_str(&format!("row {} / {}: {}\n", c.row, c.column, v));
                    n_cells += 1;
                }
            }
        }
        for (label, text) in &self.blocks {
            let (t, rep) = pol.mask_text_numbered(text, &mut map);
            report.merge_masks(&rep);
            user.push_str(&format!("\n## {label}\n{t}\n"));
        }
        if !self.prompt.is_empty() {
            let (t, rep) = pol.mask_text_numbered(&self.prompt, &mut map);
            report.merge_masks(&rep);
            user.push_str(&format!("\n## Request\n{t}\n"));
        }
        Payload {
            task: self.task,
            system: self.system,
            user,
            schema: self.schema,
            report,
            n_columns: keep.len(),
            n_rows,
            n_cells,
            block_labels: self.blocks.iter().map(|(l, _)| l.clone()).collect(),
            map,
        }
    }
}

/// Immutable once built. To send it, the user approves it (`approve`), which yields an `ApprovedPayload`.
#[derive(Clone)]
pub struct Payload {
    task: Task,
    system: String,
    user: String,
    schema: Option<Value>,
    report: RedactionReport,
    n_columns: usize,
    n_rows: usize,
    n_cells: usize,
    block_labels: Vec<String>,
    map: PlaceholderMap,
}

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the local placeholder mapping must never show up in debug output
        f.debug_struct("Payload").field("task", &self.task).field("bytes", &self.byte_len()).finish_non_exhaustive()
    }
}

impl Payload {
    pub fn builder(task: Task) -> PayloadBuilder {
        PayloadBuilder {
            task,
            system: String::new(),
            columns: vec![],
            rows: vec![],
            cells: vec![],
            blocks: vec![],
            prompt: String::new(),
            schema: None,
            policy: RedactionPolicy::default(),
        }
    }
    pub fn task(&self) -> Task {
        self.task
    }
    pub fn system(&self) -> &str {
        &self.system
    }
    pub fn user(&self) -> &str {
        &self.user
    }
    pub fn response_schema(&self) -> Option<&Value> {
        self.schema.as_ref()
    }
    pub fn report(&self) -> &RedactionReport {
        &self.report
    }
    pub fn column_count(&self) -> usize {
        self.n_columns
    }
    pub fn sample_row_count(&self) -> usize {
        self.n_rows
    }
    pub fn cell_count(&self) -> usize {
        self.n_cells
    }
    pub fn block_labels(&self) -> &[String] {
        &self.block_labels
    }
    /// The full text shown to the user for approval: system, user message and response schema.
    pub fn outbound_text(&self) -> String {
        let mut s = format!("{}\n\n---\n\n{}", self.system, self.user);
        if let Some(sc) = &self.schema {
            s.push_str("\n--- response schema ---\n");
            s.push_str(&sc.to_string());
        }
        s
    }
    /// SHA-256 (hex) of the exact outbound text: identifies what was sent without storing it.
    pub fn sha256(&self) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(self.outbound_text().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }
    /// Map placeholders (`<EMAIL_1>`, `col_2`) in a model answer back to the real values, locally.
    pub fn unmask(&self, s: &str) -> Unmasked {
        self.map.unmask(s, false)
    }
    /// Same, for a raw JSON text: replacements are JSON-escaped so the text stays valid JSON.
    pub fn unmask_json(&self, raw_json: &str) -> Unmasked {
        self.map.unmask(raw_json, true)
    }
    pub fn byte_len(&self) -> usize {
        self.outbound_text().len()
    }
    /// One line for the sent log: what, never the content.
    pub fn summary(&self) -> String {
        format!(
            "{}: {} cols, {} sample rows, {} cells, {} masked, {} excluded cols{}",
            self.task.as_str(),
            self.n_columns,
            self.n_rows,
            self.n_cells,
            self.report.total_masked(),
            self.report.excluded_columns.len(),
            if self.report.schema_only { ", schema only" } else { "" }
        )
    }
    /// Call ONLY after the user confirmed this exact payload in the UI.
    pub fn approve(self) -> ApprovedPayload {
        ApprovedPayload { inner: self, approval: Approval::Preview }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// The user confirmed this exact payload in a preview.
    Preview,
    /// The payload is inside a scope the user approved earlier in the session.
    Scope,
}
impl Approval {
    pub fn as_str(self) -> &'static str {
        match self {
            Approval::Preview => "preview",
            Approval::Scope => "scope",
        }
    }
}

/// A payload the user approved. The only thing a send accepts. Fields are private: no mutation after approval.
#[derive(Debug, Clone)]
pub struct ApprovedPayload {
    inner: Payload,
    approval: Approval,
}

impl ApprovedPayload {
    pub fn payload(&self) -> &Payload {
        &self.inner
    }
    pub fn approval(&self) -> Approval {
        self.approval
    }
}

/// Why a payload is not covered by an approved scope: the UI then shows the full preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutsideScope {
    Revoked,
    Task,
    Schema,
    CellValues,
    Block(String),
    TooLarge { bytes: usize, max: usize },
}

/// A scope the user approved ONCE for the session, e.g. "column names + the current SQL line, no cell values".
/// Not serializable, not persisted: it lives in memory for the session. Later requests inside it skip the
/// preview (each is still logged); anything outside gets `OutsideScope` and a full preview.
#[derive(Debug, Clone)]
pub struct ApprovalScope {
    task: Task,
    schema: bool,
    cell_values: bool,
    blocks: Vec<String>,
    max_bytes: usize,
    revoked: bool,
}

impl ApprovalScope {
    /// Nothing allowed yet: no schema, no cell values, no blocks, 0 bytes.
    pub fn new(task: Task) -> Self {
        Self { task, schema: false, cell_values: false, blocks: vec![], max_bytes: 0, revoked: false }
    }
    pub fn allow_schema(mut self) -> Self {
        self.schema = true;
        self
    }
    pub fn allow_cell_values(mut self) -> Self {
        self.cell_values = true;
        self
    }
    pub fn allow_block(mut self, label: &str) -> Self {
        self.blocks.push(label.into());
        self
    }
    pub fn max_bytes(mut self, n: usize) -> Self {
        self.max_bytes = n;
        self
    }
    pub fn revoke(&mut self) {
        self.revoked = true;
    }
    pub fn approve(&self, p: Payload) -> std::result::Result<ApprovedPayload, OutsideScope> {
        if self.revoked {
            return Err(OutsideScope::Revoked);
        }
        if p.task != self.task {
            return Err(OutsideScope::Task);
        }
        if (p.n_rows > 0 || p.n_cells > 0) && !self.cell_values {
            return Err(OutsideScope::CellValues);
        }
        if p.n_columns > 0 && !self.schema {
            return Err(OutsideScope::Schema);
        }
        if let Some(l) = p.block_labels.iter().find(|l| !self.blocks.contains(l)) {
            return Err(OutsideScope::Block(l.clone()));
        }
        let bytes = p.byte_len();
        if bytes > self.max_bytes {
            return Err(OutsideScope::TooLarge { bytes, max: self.max_bytes });
        }
        Ok(ApprovedPayload { inner: p, approval: Approval::Scope })
    }
}

/// The payload of the "test the key" button: no user data at all.
pub fn ping_payload() -> Payload {
    Payload::builder(Task::Ping).system("Reply with the single word: ok").prompt("ping").build()
}
