#![allow(dead_code)]
use csvedit_control::policy::PathPolicy;
use csvedit_control::*;
use std::path::{Path, PathBuf};

pub fn corpus(name: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/corpus").join(name) }

/// A temp dir holding copies of corpus files + a controller allowed on that dir.
pub struct Fx { pub dir: tempfile::TempDir, pub ctl: CoreController }
pub fn fx(write: bool) -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let mut p = PathPolicy::new();
    p.allow_dir(dir.path()).unwrap();
    Fx { ctl: CoreController::new(p, write), dir }
}
impl Fx {
    pub fn copy(&self, name: &str) -> String { let d = self.dir.path().join(name); std::fs::copy(corpus(name), &d).unwrap(); d.to_string_lossy().into_owned() }
    pub fn write(&self, name: &str, body: &str) -> String { let d = self.dir.path().join(name); std::fs::write(&d, body).unwrap(); d.to_string_lossy().into_owned() }
    pub fn run(&mut self, c: Command) -> Result<Reply, ControlError> { self.ctl.execute(c) }
    pub fn open(&mut self, path: &str) -> TabId { self.open_with(path, OpenSpec::default()) }
    pub fn open_with(&mut self, path: &str, spec: OpenSpec) -> TabId {
        match self.run(Command::OpenFile { path: path.into(), spec }).unwrap() { Reply::Opened { tab, .. } => tab.id, o => panic!("{o:?}") }
    }
    pub fn range(&mut self, tab: &str, row: usize, rows: usize) -> RangePage {
        match self.run(Command::ReadRange { tab: tab.into(), view: None, row, rows, col: 0, cols: 0 }).unwrap() { Reply::Range(r) => r, o => panic!("{o:?}") }
    }
    pub fn bytes(&self, tab: &str) -> Vec<u8> { self.ctl.table(tab).unwrap().to_bytes() }
}
pub fn sc(_tab: &str, row: usize, col: &str, v: &str) -> Edit { Edit::SetCell { row, column: col.into(), value: v.into() } }
