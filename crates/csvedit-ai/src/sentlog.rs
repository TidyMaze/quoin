//! Append-only local log of every outbound attempt: what, when (UTC), provider, byte count. Never the key, never the content.
use crate::error::{AiError, Result};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug)]
pub struct SentLog {
    path: PathBuf,
    lock: Mutex<()>,
}

pub struct Entry<'a> {
    pub request_id: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub task: &'a str,
    pub summary: &'a str,
    /// The exact text sent (None when the user turned text logging off).
    pub text: Option<&'a str>,
    pub sha256: &'a str,
    pub bytes: usize,
    pub attempt: usize,
    pub est_tokens_in: u64,
    pub est_cost_usd: f64,
    /// "preview" or "scope".
    pub approval: &'a str,
}

/// Outcome of one request (after its last attempt).
pub struct ResultEntry<'a> {
    pub request_id: &'a str,
    /// "ok", "failed" or "cancelled".
    pub status: &'a str,
    pub error_class: Option<&'a str>,
    pub model_requested: &'a str,
    pub model_actual: Option<&'a str>,
    pub fallback_used: bool,
    pub tokens_in: Option<u64>,
    pub tokens_out: Option<u64>,
    pub est_cost_usd: f64,
    pub actual_cost_usd: Option<f64>,
    pub sha256: &'a str,
}

pub fn utc_now() -> String {
    let fmt = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]T[hour]:[minute]:[second]Z").expect("format");
    time::OffsetDateTime::now_utc().format(&fmt).expect("format now")
}

impl SentLog {
    /// Creates the file if missing (append mode); the parent directory must exist.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        OpenOptions::new().create(true).append(true).open(&path).map_err(|e| AiError::SentLog(e.to_string()))?;
        Ok(Self { path, lock: Mutex::new(()) })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// One JSON line, appended with O_APPEND. Fails (and therefore blocks the send) if it cannot be written.
    pub fn append(&self, e: &Entry<'_>) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        self.write_line(e)
    }

    /// Atomically (under the log lock): refuse if this month's spend plus the estimate exceeds the cap, else append.
    pub fn append_capped(&self, e: &Entry<'_>, cap_usd: f64) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        let spent = self.month_spend_locked();
        if spent + e.est_cost_usd > cap_usd {
            return Err(AiError::CapReached { spent_usd: spent, cap_usd, estimate_usd: e.est_cost_usd });
        }
        self.write_line(e)
    }

    fn write_line(&self, e: &Entry<'_>) -> Result<()> {
        let mut line = serde_json::json!({
            "ts": utc_now(), "event": "attempt", "request_id": e.request_id, "provider": e.provider, "model": e.model,
            "task": e.task, "summary": e.summary, "bytes": e.bytes, "attempt": e.attempt, "sha256": e.sha256,
            "est_tokens_in": e.est_tokens_in, "est_cost_usd": e.est_cost_usd, "approval": e.approval,
        });
        if let Some(t) = e.text {
            line["text"] = serde_json::Value::String(t.to_string());
        }
        self.write_value(&line)
    }

    fn write_value(&self, line: &serde_json::Value) -> Result<()> {
        let mut f = OpenOptions::new().append(true).open(&self.path).map_err(|e| AiError::SentLog(e.to_string()))?;
        writeln!(f, "{line}").map_err(|e| AiError::SentLog(e.to_string()))?;
        f.flush().map_err(|e| AiError::SentLog(e.to_string()))
    }

    /// Record how a request ended. Best effort by design: the attempt lines already hold the upper-bound cost.
    pub fn append_result(&self, r: &ResultEntry<'_>) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        let mut v = serde_json::json!({
            "ts": utc_now(), "event": "result", "request_id": r.request_id, "status": r.status,
            "model_requested": r.model_requested, "fallback_used": r.fallback_used,
            "est_cost_usd": r.est_cost_usd, "sha256": r.sha256,
        });
        if let Some(c) = r.error_class { v["error_class"] = c.into(); }
        if let Some(m) = r.model_actual { v["model_actual"] = m.into(); }
        if let Some(t) = r.tokens_in { v["tokens_in"] = t.into(); }
        if let Some(t) = r.tokens_out { v["tokens_out"] = t.into(); }
        if let Some(c) = r.actual_cost_usd { v["actual_cost_usd"] = c.into(); }
        self.write_value(&v)
    }

    /// Estimated spend of the current UTC month (sum of `est_cost_usd` of this month's lines).
    pub fn month_spend_usd(&self) -> f64 {
        let _g = self.lock.lock().unwrap();
        self.month_spend_locked()
    }

    /// This UTC month: per request, the actual cost when an "ok" result recorded one, else the sum of the
    /// attempts' upper-bound estimates (failed or cancelled requests may still have been billed).
    fn month_spend_locked(&self) -> f64 {
        let month = utc_now()[..7].to_string();
        let raw = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut est: std::collections::HashMap<String, f64> = Default::default();
        let mut actual: std::collections::HashMap<String, f64> = Default::default();
        for (n, v) in raw.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).enumerate() {
            let id = v["request_id"].as_str().map(String::from).unwrap_or_else(|| format!("legacy-{n}"));
            if v["event"] == "result" {
                if v["status"] == "ok" {
                    if let Some(c) = v["actual_cost_usd"].as_f64() {
                        actual.insert(id, c);
                    }
                }
            } else if v["ts"].as_str().is_some_and(|t| t.starts_with(&month)) {
                *est.entry(id).or_default() += v["est_cost_usd"].as_f64().unwrap_or(0.0);
            }
        }
        est.iter().map(|(id, e)| actual.get(id).copied().unwrap_or(*e)).sum()
    }

    /// User action "Clear": removes the stored texts but keeps the metadata and costs, so the spend cap still holds.
    pub fn erase_texts(&self) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        let raw = std::fs::read_to_string(&self.path).map_err(|e| AiError::SentLog(e.to_string()))?;
        let mut out = String::new();
        for l in raw.lines() {
            match serde_json::from_str::<serde_json::Value>(l) {
                Ok(mut v) => {
                    if let Some(o) = v.as_object_mut() {
                        o.remove("text");
                    }
                    out.push_str(&v.to_string());
                    out.push('\n');
                }
                Err(_) => {
                    out.push_str(l);
                    out.push('\n');
                }
            }
        }
        self.replace(&out)
    }

    /// User action "Erase everything": empties the log. This also resets the month's spend (the user's choice).
    pub fn erase_all(&self) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        self.replace("")
    }

    fn replace(&self, content: &str) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, content).map_err(|e| AiError::SentLog(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| AiError::SentLog(e.to_string()))
    }
}
