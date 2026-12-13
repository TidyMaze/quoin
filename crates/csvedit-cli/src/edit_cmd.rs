//! `csvedit edit FILE --set R:C=VALUE ... [-o OUT]`: core `set_value` + atomic `save` (unedited cells keep raw bytes).
use crate::{open_clean, Input};
use std::path::PathBuf;

pub fn run(i: &Input, set: &[String], output: Option<PathBuf>) -> Result<u8, String> {
    let mut t = open_clean(i)?;
    for spec in set {
        let bad = || format!("bad --set {spec:?} (want ROW:COL=VALUE, 0-based, header is row 0)");
        let (pos, val) = spec.split_once('=').ok_or_else(bad)?;
        let (r, c) = pos.split_once(':').ok_or_else(bad)?;
        let (r, c): (usize, usize) = (r.parse().map_err(|_| bad())?, c.parse().map_err(|_| bad())?);
        t.set_value(r, c, val).map_err(|e| format!("{spec}: {e}"))?;
    }
    t.save(&output.unwrap_or_else(|| i.file.clone())).map_err(|e| e.to_string())?;
    Ok(0)
}
