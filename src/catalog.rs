use crate::config::Runs;
use fsearch::{
    index::Index,
    live::Live,
    walk::{FLAG_HIDDEN, KIND_DIR},
};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, collections::HashMap, ops::Range, os::unix::ffi::OsStrExt, path::Path, sync::Arc};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub path: String,
    pub size: u64,
    pub partial: bool,
    pub kind: u8,
    pub modified: i64,
    pub created: i64,
    pub accessed: i64,
    pub attributes: u32,
    pub detail: String,
    pub score: i32,
    pub source: String,
    pub line: usize,
}
pub fn split(p: &str) -> (&str, &str) {
    let p = if p.starts_with('/') { p.trim_end_matches('/') } else { p.trim_end_matches(['/', '\\']) };
    let cut = if p.starts_with('/') { p.rfind('/') } else { p.rfind(['/', '\\']) };
    match cut {
        Some(i) => (&p[..i.max(1)], &p[i + 1..]),
        None => ("", p),
    }
}
pub fn ext(name: &str) -> &str {
    name.rsplit_once('.').filter(|(a, _)| !a.is_empty()).map_or("", |v| v.1)
}
impl Row {
    pub fn name(&self) -> &str {
        split(&self.path).1
    }
    pub fn dir(&self) -> &str {
        split(&self.path).0
    }
    pub fn folder(&self) -> bool {
        self.kind & 3 == KIND_DIR
    }
    pub fn hidden(&self) -> bool {
        self.kind & FLAG_HIDDEN != 0 || self.name().starts_with('.')
    }
    pub fn flags(&self) -> u32 {
        if self.attributes != 0 {
            return self.attributes;
        }
        let f = if self.folder() {
            16
        } else if self.kind & 3 == 2 {
            1024
        } else {
            32
        };
        if self.hidden() { f | 2 } else { f }
    }
    /// Enrich a live result only when displaying or exporting its details.
    /// Do not replace the snapshot's totals, or touch paths in an offline list.
    pub fn optional_fields(&mut self) {
        use std::os::macos::fs::MetadataExt;
        if !self.source.is_empty() || !crate::allowed(Path::new(&self.path)) {
            return;
        }
        let Ok(m) = std::fs::symlink_metadata(&self.path) else { return };
        if m.is_dir() != self.folder()
            || m.is_symlink() != (self.kind & 3 == 2)
            || self.modified != 0 && self.modified != m.st_mtime()
            || !m.is_dir() && self.size != m.len()
        {
            return;
        }
        self.created = m.st_birthtime();
        self.accessed = m.st_atime();
        self.attributes =
            self.flags() | u32::from(m.permissions().readonly()) | if m.st_flags() & 0x8000 != 0 { 2 } else { 0 };
    }
    pub fn stat(&mut self) {
        if !self.source.is_empty() {
            return;
        }
        use std::os::macos::fs::MetadataExt;
        if let Ok(m) = std::fs::symlink_metadata(&self.path) {
            if !m.is_dir() {
                self.size = m.len();
            }
            self.modified = m.st_mtime();
            self.created = m.st_birthtime();
            self.accessed = m.st_atime();
            self.kind = if m.is_dir() {
                1
            } else if m.is_symlink() {
                2
            } else {
                0
            };
            if m.st_flags() & 0x8000 != 0 {
                self.kind |= FLAG_HIDDEN;
            }
            self.attributes = self.flags() | if m.permissions().readonly() { 1 } else { 0 };
        }
    }
}
#[derive(Default)]
pub(crate) struct Folders {
    pub ids: Vec<u32>,
    pub sizes: std::sync::OnceLock<Vec<fsearch::sizes::Total>>,
}
/// Snapshot shares the read-only compressed mmap with FSearch. Result lists
/// contain 32-bit IDs. No path allocation occurs until a row needs one.
pub struct Catalog {
    pub(crate) folders: std::sync::OnceLock<Folders>,
    pub(crate) visible_files: std::sync::OnceLock<Option<Vec<u64>>>,
    pub(crate) refreshing: Vec<Vec<u8>>,
    stale_bytes: HashMap<u32, u64>,
    pub base: Option<Arc<Index>>,
    pub extra: Vec<Row>,
    pub spans: Vec<Range<u32>>,
    pub sizes: Arc<fsearch::sizes::Delta>,
    pub dead: Vec<u64>,
    pub offset: u32,
    pub delta: HashMap<String, Vec<u32>>,
}
pub(crate) fn range_bits(a: usize, z: usize, words: &mut [u64]) {
    assign_bits(a, z, words, true)
}
pub(crate) fn assign_bits(a: usize, z: usize, words: &mut [u64], value: bool) {
    if a >= z {
        return;
    }
    let l = a / 64;
    let r = (z - 1) / 64;
    let first = u64::MAX << (a % 64);
    let last = u64::MAX >> (63 - (z - 1) % 64);
    let assign = |word: &mut u64, mask: u64| {
        if value { *word |= mask } else { *word &= !mask }
    };
    if l == r {
        assign(&mut words[l], first & last);
        return;
    }
    assign(&mut words[l], first);
    words[l + 1..r].fill(if value { !0 } else { 0 });
    assign(&mut words[r], last);
}
impl Catalog {
    pub fn live(l: &Live) -> Self {
        Self::hiding(l, &fsearch::volumes::busy())
    }
    pub(crate) fn hiding(l: &Live, busy: &[Vec<u8>]) -> Self {
        let b = &l.base;
        let mut spans = fsearch::roots::paths()
            .iter()
            .filter_map(|p| {
                let d = b.dir_of(b.lookup(p)?)? as usize;
                Some(b.dir_start(d)..b.dir_end(d))
            })
            .collect::<Vec<_>>();
        spans.sort_by_key(|r| r.start);
        let mut last = 0;
        for span in &mut spans {
            span.start = span.start.max(last);
            last = last.max(span.end)
        }
        spans.retain(|r| !r.is_empty());
        let mut dead = l.dead_words().to_vec();
        let mut stale_bytes = HashMap::new();
        for path in busy {
            let hidden = l.total_for(path).map_or(0, |t| t.bytes);
            let mut p = path.as_slice();
            while p.len() > 1 {
                let Some(end) = p.iter().rposition(|b| *b == b'/') else { break };
                p = &p[..end.max(1)];
                if let Some(k) = b.lookup(p) {
                    let old = stale_bytes.entry(k).or_insert(0u64);
                    *old = old.saturating_add(hidden);
                }
            }
            if let Some(id) = b.lookup(path) {
                dead[id as usize / 64] |= 1 << (id % 64);
                if let Some(d) = b.dir_of(id) {
                    range_bits(b.dir_start(d as usize) as usize, b.dir_end(d as usize) as usize, &mut dead);
                }
            }
        }
        for p in fsearch::walk::SKIP.get().into_iter().flatten() {
            if let Some(i) = b.lookup(p) {
                dead[i as usize / 64] |= 1 << (i % 64)
            }
        }
        let mut extra = Vec::with_capacity(l.over.len());
        let mut delta: HashMap<String, Vec<u32>> = HashMap::new();
        for (path, v) in &l.over {
            if busy.iter().any(|p| path == p || path.starts_with(p) && path.get(p.len()) == Some(&b'/'))
                || !fsearch::roots::contains(path)
                || fsearch::walk::blocked(path)
                || fsearch::roots::paths().iter().any(|root| root == path)
            {
                continue;
            }
            let path = String::from_utf8_lossy(path).into_owned();
            delta.entry(split(&path).0.into()).or_default().push((b.n + extra.len()) as u32);
            let t = l.ledger.delta.overlay(b, path.as_bytes(), v.size, v.kind);
            extra.push(Row {
                path,
                size: t.bytes,
                partial: t.partial,
                kind: v.kind,
                modified: v.mtime as i64,
                ..Default::default()
            });
        }
        Self {
            folders: Default::default(),
            visible_files: Default::default(),
            refreshing: busy.to_vec(),
            stale_bytes,
            base: Some(b.clone()),
            sizes: l.ledger.delta.clone(),
            dead,
            spans,
            offset: b.n as u32,
            extra,
            delta,
        }
    }
    pub fn rows(rows: Vec<Row>) -> Self {
        let mut delta: HashMap<String, Vec<u32>> = HashMap::new();
        for (i, r) in rows.iter().enumerate() {
            delta.entry(r.dir().into()).or_default().push(i as u32)
        }
        Self {
            folders: Default::default(),
            visible_files: Default::default(),
            refreshing: vec![],
            stale_bytes: HashMap::new(),
            base: None,
            sizes: Default::default(),
            extra: rows,
            spans: Vec::new(),
            dead: vec![],
            offset: 0,
            delta,
        }
    }
    pub fn len(&self) -> usize {
        self.offset as usize + self.extra.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Count live results without constructing a path per item. Spans do
    /// not include synthetic ancestors or a user-selected directory itself.
    pub fn searchable_len(&self) -> usize {
        self.extra.len()
            + self
                .spans
                .iter()
                .map(|r| {
                    if r.is_empty() {
                        return 0;
                    }
                    let left = r.start as usize / 64;
                    let right = (r.end - 1) as usize / 64;
                    let mut hidden = 0;
                    for (i, &word) in self.dead.iter().enumerate().take(right + 1).skip(left) {
                        let mut w = word;
                        if i == left {
                            w &= u64::MAX << (r.start % 64);
                        }
                        if i == right {
                            w &= u64::MAX >> (63 - ((r.end - 1) % 64));
                        }
                        hidden += w.count_ones() as usize;
                    }
                    r.len() - hidden
                })
                .sum::<usize>()
    }
    /// The synthetic root holds the union of unique bytes. Its intermediate
    /// ancestors are intentionally incomplete, so only the selected roots'
    /// own flags determine whether their *combined* total is a lower bound.
    pub fn scope_total(&self) -> Option<fsearch::sizes::Total> {
        let b = self.base.as_ref()?;
        let mut total = self.total(0);
        if !fsearch::volumes::automatic() && fsearch::roots::custom() {
            total.partial = !self.refreshing.is_empty()
                || fsearch::roots::paths()
                    .iter()
                    .any(|p| !fsearch::volumes::online(p) || b.lookup(p).is_none_or(|i| self.total(i).partial));
        }
        Some(total)
    }
    pub fn valid(&self, id: u32) -> bool {
        id >= self.offset
            || (self.dead[(id / 64) as usize] & (1 << (id % 64)) == 0 && self.spans.iter().any(|r| r.contains(&id)))
    }
    pub fn path(&self, id: u32) -> String {
        if id >= self.offset {
            return self.extra[(id - self.offset) as usize].path.clone();
        }
        let mut p = Vec::with_capacity(128);
        self.base.as_ref().unwrap().path(id as usize, &mut p);
        String::from_utf8(p).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }
    pub fn with_name<R>(&self, id: u32, f: impl FnOnce(&str) -> R) -> R {
        if id >= self.offset {
            return f(self.extra[(id - self.offset) as usize].name());
        }
        let n = self.base.as_ref().unwrap().name(id as usize);
        f(&String::from_utf8_lossy(&n))
    }
    pub fn kind(&self, id: u32) -> u8 {
        if id >= self.offset {
            self.extra[(id - self.offset) as usize].kind
        } else {
            self.base.as_ref().unwrap().kind(id as usize)
        }
    }
    pub fn total(&self, id: u32) -> fsearch::sizes::Total {
        if id >= self.offset {
            let r = &self.extra[(id - self.offset) as usize];
            return fsearch::sizes::Total { bytes: r.size, partial: r.partial };
        }
        let mut value = self.sizes.read(self.base.as_ref().unwrap(), id);
        if let Some(n) = self.stale_bytes.get(&id) {
            value.bytes = value.bytes.saturating_sub(*n);
            value.partial = true
        }
        value
    }
    pub fn size(&self, id: u32) -> u64 {
        self.total(id).bytes
    }
    pub fn modified(&self, id: u32) -> i64 {
        if id >= self.offset {
            self.extra[(id - self.offset) as usize].modified
        } else {
            self.base.as_ref().unwrap().mtime(id as usize) as i64
        }
    }
    pub fn row(&self, id: u32) -> Row {
        if id >= self.offset {
            return self.extra[(id - self.offset) as usize].clone();
        }
        let t = self.total(id);
        Row {
            path: self.path(id),
            size: t.bytes,
            partial: t.partial,
            kind: self.kind(id),
            modified: self.modified(id),
            ..Default::default()
        }
    }
    pub fn children(&self, id: u32, folder: &str, mut test: impl FnMut(u32) -> bool) -> usize {
        let mut count = 0;
        if id < self.offset {
            let b = self.base.as_ref().unwrap();
            if let Some(d) = b.dir_of(id) {
                for i in b.children(d) {
                    if self.valid(i as u32) && test(i as u32) {
                        count += 1
                    }
                }
            }
        }
        for i in self.delta.get(folder).into_iter().flatten() {
            if test(*i) {
                count += 1
            }
        }
        count
    }
    pub fn under(&self, id: u32, dir: &Path) -> bool {
        if let Some(b) = &self.base
            && id < self.offset
        {
            if let Some(d) = b.lookup(dir.as_os_str().as_bytes()).and_then(|v| b.dir_of(v)) {
                return (b.dir_start(d as usize)..b.dir_end(d as usize)).contains(&id);
            }
            return false;
        }
        let p = self.path(id);
        Path::new(&p).starts_with(dir) && Path::new(&p) != dir
    }
}
pub struct Item<'a> {
    pub id: u32,
    pub c: &'a Catalog,
    pub name: &'a str,
    pub runs: &'a Runs,
    pub cancel: &'a crate::search::Cancel,
    path: OnceCell<String>,
    stat: OnceCell<Row>,
    props: OnceCell<crate::meta::Props>,
    image: OnceCell<crate::meta::Props>,
    pub snippet: OnceCell<(usize, String)>,
}
impl<'a> Item<'a> {
    pub fn new(c: &'a Catalog, id: u32, name: &'a str, runs: &'a Runs, cancel: &'a crate::search::Cancel) -> Self {
        Self {
            id,
            c,
            name,
            runs,
            cancel,
            path: OnceCell::new(),
            stat: OnceCell::new(),
            props: OnceCell::new(),
            image: OnceCell::new(),
            snippet: OnceCell::new(),
        }
    }
    pub fn path(&self) -> &str {
        self.path.get_or_init(|| self.c.path(self.id))
    }
    pub fn stat(&self) -> &Row {
        self.stat.get_or_init(|| {
            let mut r = self.c.row(self.id);
            r.stat();
            r
        })
    }
    pub fn kind(&self) -> u8 {
        self.c.kind(self.id)
    }
    pub fn folder(&self) -> bool {
        self.kind() & 3 == 1
    }
    pub fn offline(&self) -> bool {
        self.id >= self.c.offset && !self.c.extra[(self.id - self.c.offset) as usize].source.is_empty()
    }
    pub fn hidden(&self) -> bool {
        self.kind() & FLAG_HIDDEN != 0 || self.name.starts_with('.') || self.path().contains("/.")
    }
    pub fn prop(&self, k: &str) -> Option<&str> {
        if self.kind() & 3 != 0 || self.offline() || self.cancel.stale() {
            return None;
        }
        let dims = matches!(k, "width" | "height" | "bitdepth" | "orientation");
        let cache = if dims { &self.image } else { &self.props };
        cache.get_or_init(|| crate::meta::read(self.path(), dims)).get(k).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn while_replacing_a_volume_hide_only_its_rows_and_old_totals() {
        use fsearch::walk::{KIND_FILE, Listing, NONE, RawEnt};
        fn add(l: &mut Listing, name: &str, id: u32, size: u64) {
            l.ents.push(RawEnt {
                name_off: l.names.len() as u32,
                name_len: name.len() as u16,
                kind: if id != NONE { KIND_DIR } else { KIND_FILE },
                mtime: 0,
                identity: Default::default(),
                child: id,
                size,
            });
            l.names.extend_from_slice(name.as_bytes())
        }
        let mut root = Listing::default();
        add(&mut root, "Volumes", 1, 0);
        add(&mut root, "unaffected", NONE, 12);
        let mut volumes = Listing { id: 1, ..Default::default() };
        add(&mut volumes, "A", 2, 0);
        add(&mut volumes, "AB", 3, 0);
        let mut a = Listing { id: 2, ..Default::default() };
        let mut b = Listing { id: 3, ..Default::default() };
        for i in 0..1440 {
            add(&mut a, &format!("old-{i}"), NONE, 1)
        }
        add(&mut b, "unchanged", NONE, 44);
        let live = Live::new(Index::build(vec![root, volumes, a, b], 1, 1, b"/"));
        let c = Catalog::hiding(&live, &[b"/Volumes/A".to_vec()]);
        let idx = |p: &str| live.base.lookup(p.as_bytes()).unwrap();
        assert!(!c.valid(idx("/Volumes/A")));
        assert!(!c.valid(idx("/Volumes/A/old-1000")));
        assert!(c.valid(idx("/Volumes/AB/unchanged")));
        assert_eq!(c.total(idx("/Volumes/AB")).bytes, 44);
        assert_eq!(c.total(idx("/unaffected")).bytes, 12);
        let parent = c.total(idx("/Volumes"));
        assert!(parent.partial);
        assert_eq!(parent.bytes, 44);
        assert!(c.total(0).partial);
        assert_eq!(c.total(0).bytes, 56);
        assert_eq!((1..c.offset).filter(|&id| c.valid(id)).count(), 4);
        assert_eq!(Catalog::live(&live).total(idx("/Volumes")).bytes, 1484);
    }
}
