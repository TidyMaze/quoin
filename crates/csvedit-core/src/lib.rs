//! csvedit-core: strict-by-default CSV/TSV parser, validator, byte-exact table model, undo/redo, edit ops.
mod index;
mod ops;
mod parse;
mod colstats;
mod find;
mod query;
mod sidecar;
mod sort;
mod store;
mod table;
mod types;
mod ukey;
mod ovapi;
mod validate;

pub use ops::{EditError, Repair};
pub use store::MAT_LIMIT_ROWS;
pub use find::{FindIter, FindOpts, FindStep};
pub use sidecar::{ColGroup, ColSetting, Sidecar, SidecarError};
pub use sort::{Perm, SortError, SortKey, SortOpts};
pub use colstats::*;
pub use query::SortKind;
pub use table::{DiskState, SaveError, SaveTicket, Table};
pub use ovapi::{FileRow, LayoutPiece, OverlayLayout};
pub use ukey::{UKeyTicket, UNIQUE_KEY_MEM_ROWS};
pub use types::*;
pub use validate::ErrorKind;
pub use validate::ParseError;
