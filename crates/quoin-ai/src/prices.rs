//! User-editable, dated price table (USD per million tokens). A model without a price is never guessed:
//! with a spend cap active, sending to it is refused.
use crate::error::{AiError, Result};
use crate::ProviderKind;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceEntry {
    pub provider: ProviderKind,
    pub model: String,
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    /// Where the number comes from (URL or document, with its date).
    pub source: String,
    /// The rate only holds up to this many input tokens (short context); beyond it the price is unknown.
    #[serde(default)]
    pub max_input_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceTable {
    /// Date (UTC, YYYY-MM-DD) the defaults were taken from.
    pub as_of: String,
    pub entries: Vec<PriceEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub max_input_tokens: Option<u64>,
}

impl Default for PriceTable {
    /// Anthropic: the claude-api skill model table, cached 2026-11-03 (mirrors https://platform.claude.com/docs/en/about-claude/pricing).
    /// Haiku 5.5 rate is for prompts up to 100K tokens (higher beyond).
    /// OpenAI: https://developers.openai.com/api/docs/pricing read 2026-12-13 (no 'last updated' date on the page),
    /// standard tier, short context (<= 272K input tokens). Long-context rates are unknown: above the limit the price is None.
    /// There is no plain `gpt-5` row. Model ids: https://developers.openai.com/api/docs/models.
    fn default() -> Self {
        let src = "claude-api skill model table cached 2026-11-03 (platform.claude.com pricing)";
        let a = |m: &str, i: f64, o: f64| PriceEntry {
            provider: ProviderKind::Anthropic,
            model: m.into(),
            input_per_mtok: i,
            output_per_mtok: o,
            source: src.into(),
            max_input_tokens: None,
        };
        let osrc = "https://developers.openai.com/api/docs/pricing read 2026-12-13, standard tier, short context <=272K";
        let o = |m: &str, i: f64, out: f64| PriceEntry {
            provider: ProviderKind::OpenAi,
            model: m.into(),
            input_per_mtok: i,
            output_per_mtok: out,
            source: osrc.into(),
            max_input_tokens: Some(272_000),
        };
        PriceTable {
            as_of: "2026-11-03".into(),
            entries: vec![
                a("claude-sonnet-5-5", 2.0, 10.0),
                a("claude-sonnet-5", 2.0, 10.0),
                a("claude-opus-5-5", 4.0, 20.0),
                a("claude-opus-5", 5.0, 25.0),
                a("claude-opus-4-8", 5.0, 25.0),
                a("claude-sonnet-4-6", 3.0, 15.0),
                a("claude-haiku-5-5", 0.10, 0.50),
                a("claude-haiku-4-5", 1.0, 5.0),
                o("gpt-6.3-astra", 8.0, 40.0),
                o("gpt-6.2-sol", 2.0, 10.0),
                o("gpt-6.1-terra", 1.0, 5.0),
                o("gpt-6-luna", 0.10, 0.50),
                o("gpt-6.2-astra", 8.0, 40.0),
                o("gpt-6-astra", 10.0, 50.0),
                o("gpt-6.1-sol", 2.0, 10.0),
                o("gpt-6-sol", 2.0, 10.0),
                o("gpt-5.6-sol", 5.0, 30.0),
                o("gpt-5.6-terra", 2.0, 12.0),
                o("gpt-5.6-luna", 0.20, 1.20),
                o("gpt-5.5", 5.0, 30.0),
                o("gpt-5.4", 2.50, 15.0),
                o("gpt-5.4-mini", 0.75, 4.50),
                o("gpt-5.4-nano", 0.20, 1.25),
                o("gpt-5.2", 1.75, 14.0),
                o("gpt-5.1", 1.25, 10.0),
                o("gpt-4.1", 2.0, 8.0),
                o("gpt-4.1-mini", 0.40, 1.60),
                o("gpt-4o", 2.50, 10.0),
                o("gpt-4o-mini", 0.15, 0.60),
            ],
        }
    }
}

impl PriceTable {
    pub fn get(&self, p: ProviderKind, model: &str) -> Option<Price> {
        self.entries
            .iter()
            .find(|e| e.provider == p && e.model == model)
            .map(|e| Price { input_per_mtok: e.input_per_mtok, output_per_mtok: e.output_per_mtok, max_input_tokens: e.max_input_tokens })
    }

    /// Add or replace a price (a user edit).
    pub fn set(&mut self, p: ProviderKind, model: &str, input_per_mtok: f64, output_per_mtok: f64) {
        self.entries.retain(|e| !(e.provider == p && e.model == model));
        self.entries.push(PriceEntry {
            provider: p,
            model: model.into(),
            input_per_mtok,
            output_per_mtok,
            source: "set by the user".into(),
            max_input_tokens: None,
        });
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("serializable")
    }

    pub fn from_json(s: &str) -> Result<Self> {
        let t: PriceTable = serde_json::from_str(s).map_err(|e| AiError::Invalid(format!("price table: {e}")))?;
        if t.entries.iter().any(|e| !(e.input_per_mtok >= 0.0 && e.output_per_mtok >= 0.0) || !e.input_per_mtok.is_finite() || !e.output_per_mtok.is_finite()) {
            return Err(AiError::Invalid("price table: negative or non-finite price".into()));
        }
        Ok(t)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.to_json()).map_err(|e| AiError::Invalid(format!("price table: {e}")))
    }

    pub fn load(path: &Path) -> Result<Self> {
        Self::from_json(&std::fs::read_to_string(path).map_err(|e| AiError::Invalid(format!("price table: {e}")))?)
    }
}
