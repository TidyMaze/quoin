//! csvedit-control: a small, UI-agnostic control protocol for csvedit.
//!
//! * [`protocol`]: serde messages (`Command`, `Reply`, `Event`, `ControlError`).
//! * [`Controller`]: the trait a host implements (the GUI, or the reference [`CoreController`]).
//! * [`transport`]: line-delimited JSON over a private Unix domain socket (0600, random per-launch token).
//! * [`policy`]: path sandbox.
//!
//! See `design/control.md`. Indexes in this protocol are 1-based; row 0 is the header row.
pub mod controller;
pub mod core_impl;
pub mod policy;
pub mod protocol;
pub mod transport;

pub use controller::Controller;
pub use core_impl::{Caps, CoreController};
pub use protocol::*;
