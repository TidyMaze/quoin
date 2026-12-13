//! csvedit-ai: the OPTIONAL AI layer. Off by default; no network unless the user opted in and approved the exact payload.
//!
//! An unapproved payload cannot be sent:
//! ```compile_fail
//! # async fn f(c: csvedit_ai::AiClient, p: csvedit_ai::payload::Payload) {
//! let t = tokio_util::sync::CancellationToken::new();
//! let _ = c.complete(p, &t, &mut |_| {}).await;
//! # }
//! ```
//! ...while the approved one is accepted:
//! ```no_run
//! # async fn f(c: csvedit_ai::AiClient, p: csvedit_ai::payload::Payload) {
//! let t = tokio_util::sync::CancellationToken::new();
//! let _ = c.complete(p.approve(), &t, &mut |_| {}).await;
//! # }
//! ```
pub mod anthropic;
pub mod client;
pub mod cost;
pub mod error;
pub mod features;
pub mod killswitch;
pub mod openai;
pub mod payload;
pub mod prices;
pub mod provider;
pub mod redact;
pub mod secret;
pub mod sentlog;
pub mod sse;

pub use client::{AiClient, AiConfig};
pub use error::{AiError, Result};
pub use killswitch::KillSwitch;
pub use provider::{Completion, ProviderKind, RetryPolicy, Usage};
pub use secret::{scrub, KeyStore, KeychainStore, MemoryKeyStore, Secret};
pub use sentlog::SentLog;
