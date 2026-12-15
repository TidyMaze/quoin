//! Token and cost estimate shown BEFORE sending. Approximate on purpose: about 3 bytes per token (conservative).
use crate::payload::Payload;
use crate::ProviderKind;

#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    pub input_tokens: u64,
    pub max_output_tokens: u64,
    /// Upper bound in USD (all output tokens used). None when the price of the model is not known: we do not invent prices.
    pub usd_max: Option<f64>,
    pub approximate: bool,
}

pub fn estimate(payload: &Payload, p: ProviderKind, model: &str, max_output_tokens: u64) -> Estimate {
    estimate_priced(payload, p, model, max_output_tokens, &crate::prices::PriceTable::default())
}

pub fn estimate_priced(payload: &Payload, p: ProviderKind, model: &str, max_output_tokens: u64, prices: &crate::prices::PriceTable) -> Estimate {
    let input_tokens = (payload.byte_len() as u64).div_ceil(3).max(1);
    let usd_max = prices.get(p, model).filter(|pr| pr.max_input_tokens.is_none_or(|m| input_tokens <= m)).map(|pr| (input_tokens as f64 * pr.input_per_mtok + max_output_tokens as f64 * pr.output_per_mtok) / 1e6);
    Estimate { input_tokens, max_output_tokens, usd_max, approximate: true }
}
