use thiserror::Error;

/// Every message here is built by us from status codes and short bodies, then scrubbed of the key.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI is turned off (no opt-in); nothing was sent")]
    Disabled,
    #[error("AI kill switch is engaged; nothing was sent")]
    KillSwitch,
    #[error("no API key stored for {0}")]
    NoKey(String),
    #[error("key store error: {0}")]
    KeyStore(String),
    #[error("refused endpoint {0}: only https or loopback http is allowed")]
    BadEndpoint(String),
    #[error("monthly AI spend cap reached: {spent_usd:.4} USD spent + {estimate_usd:.4} estimated > {cap_usd:.2} USD cap; nothing was sent")]
    CapReached { spent_usd: f64, cap_usd: f64, estimate_usd: f64 },
    #[error("this request is estimated at {estimate_usd:.4} USD, above the per-request cap of {cap_usd:.4} USD; nothing was sent")]
    RequestCapExceeded { estimate_usd: f64, cap_usd: f64 },
    #[error("no price known for model {0}: set a price in the settings so the spend cap can be enforced; nothing was sent")]
    Unpriced(String),
    #[error("request cancelled")]
    Cancelled,
    #[error("request timed out")]
    Timeout,
    #[error("network error: {0}")]
    Network(String),
    #[error("provider returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("the provider declined the request ({0})")]
    Refused(String),
    #[error("response was cut short ({0})")]
    Truncated(String),
    #[error("could not write the sent log: {0}")]
    SentLog(String),
    #[error("malformed model output: {0}")]
    Malformed(String),
    #[error("invalid proposal: {0}")]
    Invalid(String),
}

impl AiError {
    /// Stable class for the UI (maps to the `ai.err.<class>` message keys).
    pub fn class(&self) -> &'static str {
        match self {
            AiError::Disabled => "disabled",
            AiError::KillSwitch => "kill_switch",
            AiError::NoKey(_) => "no_key",
            AiError::KeyStore(_) => "key_store",
            AiError::BadEndpoint(_) => "endpoint",
            AiError::CapReached { .. } | AiError::RequestCapExceeded { .. } => "cap",
            AiError::Unpriced(_) => "unpriced",
            AiError::Cancelled => "cancelled",
            AiError::Timeout => "timeout",
            AiError::Network(_) => "network",
            AiError::Http { status: 401 | 403, .. } => "auth",
            AiError::Http { status: 429, .. } => "rate_limit",
            AiError::Http { .. } => "http",
            AiError::Refused(_) => "refused",
            AiError::Truncated(_) => "truncated",
            AiError::SentLog(_) => "log",
            AiError::Malformed(_) => "bad_output",
            AiError::Invalid(_) => "invalid_proposal",
        }
    }
}

pub type Result<T> = std::result::Result<T, AiError>;
