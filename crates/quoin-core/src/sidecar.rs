//! Settings the owner sets on a file (column types with locale and date format, unique key, frozen/hidden/ordered/grouped columns)
//! live in `<file>.quoin.json` next to the CSV: written atomically and only when something is set (an empty set removes the file),
//! never touching the CSV bytes. Loading is strict: unknown fields, an unknown version, a bad type or equal decimal/thousands
//! separators are an error the caller reports; the CSV opens regardless (open it first, load the sidecar separately).
//! Columns are matched by header name.
use crate::colstats::{ColType, DateFmt, NumLocale, TypeSpec};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;

#[derive(Debug)]
pub enum SidecarError { Io(std::io::Error), Parse(String), Version(u32), Invalid(String) }
impl std::fmt::Display for SidecarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SidecarError::Io(e) => write!(f, "sidecar: {e}"),
            SidecarError::Parse(e) => write!(f, "sidecar is not valid: {e}"),
            SidecarError::Version(v) => write!(f, "sidecar version {v} is not supported (this build reads version {VERSION})"),
            SidecarError::Invalid(e) => write!(f, "sidecar setting is invalid: {e}"),
        }
    }
}
impl std::error::Error for SidecarError {}
impl From<std::io::Error> for SidecarError { fn from(e: std::io::Error) -> Self { SidecarError::Io(e) } }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColSetting {
    pub name: String,
    /// int, float, bool, date, datetime, enum, text
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    /// One character each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands: Option<String>,
    /// iso, dmy, mdy, or a pattern with %Y %m %d %H %M %S
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColGroup { pub name: String, pub columns: Vec<String> }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    #[serde(default)]
    pub columns: Vec<ColSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unique_key: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub frozen_cols: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// Display order of the columns (names); columns not listed keep their place after the listed ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<ColGroup>,
    /// Columns the user marked "show as labels" (pills in the grid); none by default (owner 2026-12-16, T52).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}
fn is_zero(n: &usize) -> bool { *n == 0 }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Doc { version: u32, #[serde(flatten)] s: Sidecar }
#[derive(Serialize)]
struct DocOut<'a> { version: u32, #[serde(flatten)] s: &'a Sidecar }

fn ty_of(s: &str) -> Option<ColType> {
    Some(match s { "int" => ColType::Int, "float" => ColType::Float, "bool" => ColType::Bool, "date" => ColType::Date, "datetime" => ColType::Datetime, "enum" => ColType::Enum, "text" => ColType::Text, _ => return None })
}
fn one_char(s: &str) -> Option<char> { let mut c = s.chars(); let x = c.next()?; c.next().is_none().then_some(x) }

impl ColSetting {
    pub fn to_spec(&self) -> Result<Option<TypeSpec>, String> {
        let Some(t) = &self.ty else { return Ok(None) };
        let ty = ty_of(t).ok_or_else(|| format!("column {:?}: unknown type {t:?}", self.name))?;
        let dec = match &self.decimal { Some(s) => one_char(s).ok_or_else(|| format!("column {:?}: decimal must be one character", self.name))?, None => '.' };
        let th = match &self.thousands { Some(s) => Some(one_char(s).ok_or_else(|| format!("column {:?}: thousands must be one character", self.name))?), None => None };
        let locale = NumLocale::new(dec, th).map_err(|e| format!("column {:?}: {e}", self.name))?;
        let date = match self.date.as_deref() { None | Some("auto") => DateFmt::Auto, Some("iso") => DateFmt::Iso, Some("dmy") => DateFmt::Dmy, Some("mdy") => DateFmt::Mdy,
            Some(p) if p.contains('%') => DateFmt::Custom(p.to_string()), Some(p) => return Err(format!("column {:?}: unknown date format {p:?}", self.name)) };
        Ok(Some(TypeSpec { ty, locale, date }))
    }
    pub fn from_spec(name: &str, s: &TypeSpec) -> ColSetting {
        ColSetting { name: name.to_string(), ty: Some(s.ty.name().to_string()),
            decimal: (s.locale.decimal != '.').then(|| s.locale.decimal.to_string()), thousands: s.locale.thousands.map(|c| c.to_string()),
            date: match &s.date { DateFmt::Auto => None, DateFmt::Iso => Some("iso".into()), DateFmt::Dmy => Some("dmy".into()), DateFmt::Mdy => Some("mdy".into()), DateFmt::Custom(p) => Some(p.clone()) } }
    }
}

impl Sidecar {
    pub fn path_for(csv: &Path) -> PathBuf { let mut s = csv.as_os_str().to_owned(); s.push(".quoin.json"); PathBuf::from(s) }
    pub fn is_empty(&self) -> bool { *self == Sidecar::default() }

    /// The override of column `name`: None = none set, Some(Err) = invalid (cannot happen after `load`).
    pub fn type_of(&self, name: &str) -> Option<Result<TypeSpec, String>> {
        self.columns.iter().find(|c| c.name == name).and_then(|c| c.to_spec().transpose())
    }
    /// Set (or replace) the override of a column.
    pub fn set_type(&mut self, name: &str, spec: &TypeSpec) {
        let s = ColSetting::from_spec(name, spec);
        match self.columns.iter_mut().find(|c| c.name == name) { Some(c) => *c = s, None => self.columns.push(s) }
    }
    pub fn clear_type(&mut self, name: &str) { self.columns.retain(|c| c.name != name) }

    /// None when the file does not exist; Err (to report, the CSV still opens) when it is unreadable, invalid or from a newer version.
    pub fn load(csv: &Path) -> Result<Option<Sidecar>, SidecarError> {
        let bytes = match std::fs::read(Sidecar::path_for(csv)) { Ok(b) => b, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None), Err(e) => return Err(e.into()) };
        let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| SidecarError::Parse(e.to_string()))?;
        if let Some(n) = v.get("version").and_then(|n| n.as_u64()) && n != VERSION as u64 { return Err(SidecarError::Version(n as u32)) }
        let d: Doc = serde_json::from_value(v).map_err(|e| SidecarError::Parse(e.to_string()))?;
        for c in &d.s.columns { c.to_spec().map_err(SidecarError::Invalid)?; }
        Ok(Some(d.s))
    }

    /// Atomic write (temp file + rename) next to the CSV; an empty set removes the file instead. The CSV is never opened for writing.
    pub fn save(&self, csv: &Path) -> Result<(), SidecarError> {
        let path = Sidecar::path_for(csv);
        if self.is_empty() { return match std::fs::remove_file(&path) { Ok(()) => Ok(()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()), Err(e) => Err(e.into()) } }
        for c in &self.columns { c.to_spec().map_err(SidecarError::Invalid)?; }
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let json = serde_json::to_string_pretty(&DocOut { version: VERSION, s: self }).map_err(|e| SidecarError::Parse(e.to_string()))?;
        tmp.write_all(json.as_bytes())?;
        tmp.write_all(b"\n")?;
        let _ = std::fs::set_permissions(tmp.path(), std::fs::metadata(csv).map(|m| m.permissions()).unwrap_or_else(|_| std::fs::metadata(dir).unwrap().permissions()));
        tmp.persist(&path).map_err(|e| e.error)?;
        Ok(())
    }
}
