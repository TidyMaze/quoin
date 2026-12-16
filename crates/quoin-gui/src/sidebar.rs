//! Left side bar of the redesign B+C (ADR 0032): app mark, the open file's folder (CSV/TSV files), then the open file's columns
//! with a type icon and the type word.
use quoin_core::ColType;
use std::path::{Path, PathBuf};

/// CSV/TSV files of the folder holding `file`, sorted by name (case-insensitive), the open file included. Directories are skipped.
/// An unreadable folder gives an empty list.
pub fn folder_files(file: &Path) -> Vec<PathBuf> {
    let abs = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let Some(dir) = abs.parent() else { return vec![] };
    let Ok(rd) = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }) else { return vec![] };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("csv") || x.eq_ignore_ascii_case("tsv")))
        .collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

/// Short type mark in front of a column name (mockup: `#` integer, `1.2` decimal, `D` date, `Aa` text). ASCII only: every font has it.
pub fn type_icon(t: ColType) -> &'static str {
    match t { ColType::Int => "#", ColType::Float => "1.2", ColType::Date | ColType::Datetime => "D", ColType::Bool => "T/F", ColType::Empty => "-", ColType::Enum | ColType::Text => "Aa" }
}
