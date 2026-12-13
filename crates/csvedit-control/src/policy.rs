//! Path sandbox: no tool touches a path outside the files the user opened / passed on the command line,
//! unless `--allow-path` widened it. Reads need an allowed file (or a file under an allowed directory).
//! New files (save_as / export) need their parent directory to be an allowed directory or the parent of an allowed file.
use crate::protocol::ControlError;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct PathPolicy {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl PathPolicy {
    pub fn new() -> Self { Self::default() }
    /// Allow exactly this file (and, for writing NEW files, its directory).
    pub fn allow_file(&mut self, p: &Path) -> std::io::Result<()> { let c = p.canonicalize()?; if !self.files.contains(&c) { self.files.push(c) } Ok(()) }
    /// Allow every file below this directory.
    pub fn allow_dir(&mut self, p: &Path) -> std::io::Result<()> { let c = p.canonicalize()?; if !self.dirs.contains(&c) { self.dirs.push(c) } Ok(()) }

    fn deny(path: &Path, hint: &str) -> ControlError { ControlError::PathDenied { path: path.display().to_string(), hint: hint.into() } }

    /// Canonical path of an existing file the agent may read.
    pub fn check_read(&self, p: &str) -> Result<PathBuf, ControlError> {
        let path = Path::new(p);
        let c = path.canonicalize().map_err(|e| ControlError::OpenFailed { message: format!("{p}: {e}") })?;
        if self.files.contains(&c) || self.dirs.iter().any(|d| c.starts_with(d)) { Ok(c) }
        else { Err(Self::deny(path, "only files the user opened or passed on the command line are readable; start csvedit-mcp with --allow-path DIR to widen")) }
    }

    /// Canonical destination for a write. An existing destination must itself be allowed for reading too (overwriting).
    pub fn check_write(&self, p: &str) -> Result<PathBuf, ControlError> {
        let path = Path::new(p);
        let name = path.file_name().filter(|_| !path.components().any(|c| matches!(c, Component::ParentDir))).ok_or_else(|| Self::deny(path, "invalid destination (no file name or '..')"))?;
        let parent = path.parent().filter(|x| !x.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let cp = parent.canonicalize().map_err(|e| ControlError::Io { message: format!("{}: {e}", parent.display()) })?;
        let dest = cp.join(name);
        // never write through a symlink that leaves the sandbox
        if let Ok(c) = dest.canonicalize() { if !(self.files.contains(&c) || self.dirs.iter().any(|d| c.starts_with(d))) { return Err(Self::deny(path, "destination exists and is not an allowed file")) } return Ok(c) }
        let ok = self.dirs.iter().any(|d| cp.starts_with(d)) || self.files.iter().any(|f| f.parent() == Some(cp.as_path()));
        if ok { Ok(dest) } else { Err(Self::deny(path, "new files may only be written next to an opened file or under --allow-path DIR")) }
    }
}
