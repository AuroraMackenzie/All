use all_locale::tr;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Exact,
    Fuzzy,
    Content,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Rank,
    Name,
    Path,
    Size,
    Modified,
    Extension,
    Created,
    Runs,
    LastRun,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Options {
    pub mode: Mode,
    pub case: bool,
    pub path: bool,
    pub word: bool,
    pub prefix: bool,
    pub suffix: bool,
    pub regex: bool,
    pub accents: bool,
    pub hide_hidden: bool,
    pub no_space: bool,
    pub no_punct: bool,
    pub folders_first: bool,
    pub filter: String,
    pub sort: Sort,
    pub reverse: bool,
    pub within: Option<PathBuf>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Bookmark {
    pub name: String,
    pub query: String,
    pub options: Options,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Run {
    pub count: u64,
    pub last: i64,
}
pub type Runs = BTreeMap<String, Run>;
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub language: all_locale::Language,
    pub roots: Vec<PathBuf>,
    pub exclude: Vec<PathBuf>,
    pub options: Options,
    pub history: VecDeque<Bookmark>,
    pub private: bool,
    pub bookmarks: Vec<Bookmark>,
    pub filters: BTreeMap<String, String>,
    pub runs: Runs,
    pub floating: bool,
    pub menu_bar: bool,
    pub shortcut: bool,
    pub exact_bytes: bool,
    pub zoom: i8,
    pub reveal_path: bool,
    pub columns: Vec<String>,
    pub dense: bool,
    pub home: Option<Bookmark>,
    pub generation: u64,
}
impl Prefs {
    pub fn remember(&mut self, s: &str) {
        let s = s.trim();
        if self.private || s.is_empty() {
            return;
        }
        self.history.retain(|b| b.query != s || b.options != self.options);
        self.history.push_front(Bookmark { name: s.into(), query: s.into(), options: self.options.clone() });
        self.history.truncate(80);
    }
    pub fn record(&mut self, p: &str) {
        if self.private {
            return;
        }
        let r = self.runs.entry(p.into()).or_default();
        r.last = fsearch::query::now_secs() as i64;
        r.count = r.count.saturating_add(1)
    }
    pub fn load(data: &Path) -> Result<Self, String> {
        let path = data.join("settings.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| tr!(InvalidSettings, e))
    }
    pub fn save(&self, data: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        atomic(&data.join("settings.json"), &bytes).map_err(|e| e.to_string())
    }
}
pub fn atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    let result = f.write_all(bytes).and_then(|_| f.sync_data()).and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn mkdir(p: &Path) -> Result<(), String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(p).map_err(|e| format!("{} · {e}", p.display()))
}
pub fn roots(v: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut a = Vec::new();
    for p in v {
        let real = p.canonicalize().map_err(|e| tr!(CannotAccess, p.display(), e))?;
        if !real.is_dir() {
            return Err(tr!(NotFolder, p.display()));
        }
        a.push(real)
    }
    coalesce(a)
}
/// Existing scopes survive ejection. A new selection is resolved immediately,
/// while unavailable roots stay separate until their mount boundaries are known.
pub fn adding(saved: &[PathBuf], added: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut all = saved.to_vec();
    all.extend(roots(added)?);
    coalesce(all)
}
fn coalesce(mut a: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    if a.iter().any(|p| !p.is_absolute() || p.components().any(|x| x == std::path::Component::ParentDir)) {
        return Err(tr!(AbsoluteRequired).into());
    }
    a.sort();
    a.dedup();
    let mut sorted = Vec::<PathBuf>::new();
    for p in a {
        // A traversal stops at mounts. An explicitly selected volume or
        // folder inside it must survive a broader root such as "/".
        let covered = p.is_dir()
            && sorted.iter().rev().any(|parent| {
                if !p.starts_with(parent) {
                    return false;
                }
                use std::os::unix::ffi::OsStrExt;
                !p.ancestors()
                    .take_while(|v| *v != parent.as_path())
                    .any(|v| fsearch::walk::is_mount(v.as_os_str().as_bytes()))
            });
        if !covered {
            sorted.push(p)
        }
    }
    if sorted.is_empty() {
        return Err(tr!(SelectRoot).into());
    }
    Ok(sorted)
}
pub fn cache_dir(data: &Path, p: &Prefs) -> PathBuf {
    let key = serde_json::to_vec(&("all-v5", &p.roots, &p.exclude, p.generation)).unwrap();
    data.join(&format!("{:x}", Sha256::digest(key))[..20])
}
pub fn base() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    if let Some(bundle) = exe.ancestors().find(|p| p.extension().is_some_and(|s| s == "app")) {
        return bundle.parent().unwrap().to_owned();
    }
    std::env::current_dir().unwrap_or_else(|_| exe.parent().unwrap_or(Path::new(".")).to_path_buf())
}
/// Keep existing portable settings. A shared Applications directory, a
/// read-only image or App Translocation must never receive a personal index.
pub fn data_dir() -> PathBuf {
    let dir = base();
    let portable = dir.join(".all");
    let system = dir == Path::new("/Applications")
        || dir.starts_with("/Applications")
        || dir.components().any(|c| c.as_os_str() == "AppTranslocation");
    if !system && (portable.is_dir() || writable_directory(&dir)) {
        return portable;
    }
    std::env::var_os("HOME").map_or(portable, |home| PathBuf::from(home).join("Library/Application Support/All"))
}
fn writable_directory(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return false };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe {
        libc::statfs(path.as_ptr(), &raw mut st) == 0
            && st.f_flags & libc::MNT_RDONLY as u32 == 0
            && libc::access(path.as_ptr(), libc::W_OK) == 0
    }
}

/// Normalize scope consistently across AppKit, the CLI and the optional
/// local daemon. Keep an unavailable saved folder instead of widening it.
pub fn prepare(_base: &Path, data: &Path, prefs: &mut Prefs) -> Result<(), String> {
    // The engine always skips its own database. It is a runtime detail, not
    // an exclusion chosen by the user, and should not follow a moved app.
    prefs.exclude.retain(|p| p != data);
    prefs.exclude.sort();
    prefs.exclude.dedup();
    if !prefs.roots.is_empty() {
        prefs.roots = coalesce(std::mem::take(&mut prefs.roots))?
    }
    Ok(())
}
pub fn saved_profile(data: &Path) -> Result<Prefs, String> {
    let mut prefs = Prefs::load(data)?;
    prepare(&base(), data, &mut prefs)?;
    Ok(prefs)
}
