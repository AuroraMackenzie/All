//! Exact logical bytes for files and subtrees, including the live overlay.
//! Each file contributes once per ancestor. Hard links sharing a subtree
//! use a set of ancestors, so each sibling is right as well as their parent.
use crate::{
    index::{Index, dec_size},
    walk::{FLAG_MOUNT, KIND_DIR, KIND_FILE},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Identity {
    pub ino: u64,
    /// High-resolution change time, independent of user-restorable mtime.
    pub changed: u64,
    pub dev: u32,
    pub links: u32,
}
type Key = (u32, u64);
impl Identity {
    pub(crate) fn stamp(seconds: i64, nanos: i64) -> u64 {
        (seconds.clamp(0, u32::MAX as i64) as u64) << 30 | (nanos.clamp(0, 999_999_999) as u64)
    }
    pub(crate) fn version(self) -> [u64; 2] {
        [self.ino, self.changed]
    }
    fn key(self) -> Key {
        (self.dev, self.ino)
    }
    fn linked(self) -> bool {
        self.ino != 0 && self.links > 1
    }
}
const PART: u64 = 1 << 63;
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Total {
    pub bytes: u64,
    pub partial: bool,
}
impl Total {
    pub fn from_raw(v: u64) -> Self {
        Self { bytes: v & !PART, partial: v & PART != 0 }
    }
    pub fn add(&mut self, n: u64) {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes >= PART {
            self.partial = true;
            self.bytes = PART - 1
        }
    }
    fn raw(self) -> u64 {
        self.bytes | if self.partial { PART } else { 0 }
    }
}
pub struct Builder {
    ids: Vec<Identity>,
    large: Vec<(u32, u64)>,
    incomplete: HashSet<u32>,
}
impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}
impl Builder {
    pub fn new() -> Self {
        Self { ids: vec![Identity::default()], large: Vec::new(), incomplete: HashSet::new() }
    }
    pub fn entry(&mut self, k: usize, e: &crate::walk::RawEnt) {
        if e.kind & FLAG_MOUNT != 0 {
            self.incomplete.insert(k as u32);
        }
        debug_assert_eq!(self.ids.len(), k);
        self.ids.push(e.identity);
        if e.kind & 3 != KIND_DIR && e.size >= 1 << 31 {
            self.large.push((k as u32, e.size))
        }
    }
    pub fn partial(&mut self, id: u32) {
        self.incomplete.insert(id);
    }
    pub fn finish(self, dirs: &[u32], parent: &[u32], kind: &[u8], enc: &[u32]) -> Vec<u8> {
        let mut totals = vec![Total::default(); dirs.len()];
        let mut links: HashMap<Key, Vec<u32>> = HashMap::new();
        let exact: HashMap<u32, u64> = self.large.iter().copied().collect();
        for (e, id) in self.ids.iter().enumerate().skip(1) {
            let p = parent[e] as usize;
            if kind[e] & FLAG_MOUNT != 0 {
                totals[p].partial = true
            }
            if kind[e] & 3 != KIND_FILE {
                continue;
            }
            if id.linked() {
                links.entry(id.key()).or_default().push(e as u32);
                continue;
            }
            let n = if enc[e] >> 31 != 0 { exact[&(e as u32)] } else { dec_size(enc[e]) };
            totals[p].add(n)
        }
        for k in (1..dirs.len()).rev() {
            let e = dirs[k];
            let p = parent[e as usize] as usize;
            totals[k].partial |= self.incomplete.contains(&e);
            let t = totals[k];
            totals[p].add(t.bytes);
            totals[p].partial |= t.partial;
        }
        totals[0].partial |= self.incomplete.contains(&0);
        let mut linked = Vec::<u32>::new();
        let mut visited = HashSet::new();
        for entries in links.values() {
            visited.clear();
            let first = entries[0] as usize;
            let n = if enc[first] >> 31 != 0 { exact[&entries[0]] } else { dec_size(enc[first]) };
            for &e in entries {
                linked.push(e);
                let mut p = parent[e as usize] as usize;
                loop {
                    if !visited.insert(p) {
                        break;
                    }
                    totals[p].add(n);
                    if p == 0 {
                        break;
                    }
                    p = parent[dirs[p] as usize] as usize;
                }
            }
        }
        // Identity by entry for detecting an additional link to a formerly
        // single-link file. Packed directory device IDs avoid a word per file.
        let mut devices = vec![0u32; dirs.len()];
        for (e, id) in self.ids.iter().enumerate() {
            if id.ino != 0 {
                devices[parent[e] as usize] = id.dev
            }
        }
        let mut out =
            Vec::with_capacity(24 + self.incomplete.len() * 4 + self.ids.len() * 16 + dirs.len() * 12 + self.large.len() * 12 + linked.len() * 8);
        out.extend((self.large.len() as u64).to_le_bytes());
        out.extend((linked.len() as u64).to_le_bytes());
        out.extend((self.incomplete.len() as u64).to_le_bytes());
        for t in totals {
            out.extend(t.raw().to_le_bytes())
        }
        for id in &self.ids {
            out.extend(id.ino.to_le_bytes())
        }
        // A separate cold column: name ranking never needs to touch it.
        for id in &self.ids {
            out.extend(id.changed.to_le_bytes())
        }
        for dev in devices {
            out.extend(dev.to_le_bytes())
        }
        for (i, v) in self.large {
            out.extend(i.to_le_bytes());
            out.extend(v.to_le_bytes())
        }
        linked.sort_unstable();
        for i in linked {
            out.extend(i.to_le_bytes());
            out.extend(self.ids[i as usize].links.to_le_bytes())
        }
        let mut pending = self.incomplete.into_iter().collect::<Vec<_>>();
        pending.sort_unstable();
        for i in pending {
            out.extend(i.to_le_bytes())
        }
        // This stamp and the catalog always move together in a single atomic file.
        serde_json::to_writer(&mut out, &crate::volumes::current()).expect("volume stamp");
        out
    }
}
fn word(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn small(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
pub struct Table {
    start: usize,
    inos: usize,
    stamps: usize,
    devs: usize,
    exact: HashMap<u32, u64>,
    linked: HashMap<u32, u32>,
    incomplete: Vec<u32>,
    pub(crate) drives: Vec<crate::volumes::Drive>,
}
impl Table {
    pub fn load(b: &[u8], offset: usize, n: usize, d: usize) -> Option<Table> {
        if b.len() < offset.checked_add(24)? {
            return None;
        }
        let (large, links) = (word(b, offset) as usize, word(b, offset + 8) as usize);
        let pending = word(b, offset + 16) as usize;
        if large > n || links > n || pending > n {
            return None;
        }
        let start = offset + 24;
        let inos = start.checked_add(d.checked_mul(8)?)?;
        let stamps = inos.checked_add(n.checked_mul(8)?)?;
        let devs = stamps.checked_add(n.checked_mul(8)?)?;
        let mut at = devs.checked_add(d.checked_mul(4)?)?;
        if at.checked_add(large.checked_mul(12)?)?.checked_add(links.checked_mul(8)?)?.checked_add(pending.checked_mul(4)?)? > b.len() {
            return None;
        }
        let mut exact = HashMap::with_capacity(large);
        for _ in 0..large {
            let e = small(b, at);
            if e as usize >= n {
                return None;
            }
            exact.insert(e, word(b, at + 4));
            at += 12
        }
        let mut linked = HashMap::with_capacity(links);
        for _ in 0..links {
            let e = small(b, at);
            if e as usize >= n {
                return None;
            }
            linked.insert(e, small(b, at + 4));
            at += 8
        }
        let mut incomplete = Vec::with_capacity(pending);
        for _ in 0..pending {
            let e = small(b, at);
            if e as usize >= n {
                return None;
            }
            incomplete.push(e);
            at += 4
        }
        let drives = serde_json::from_slice(&b[at..]).ok()?;
        Some(Table { start, inos, stamps, devs, exact, linked, incomplete, drives })
    }
    pub fn exact(&self, i: u32) -> Option<u64> {
        self.exact.get(&i).copied()
    }
}
impl Index {
    pub fn dir_total(&self, d: u32) -> Total {
        Total::from_raw(word(&self.map, self.sizes.start + d as usize * 8))
    }
    pub fn file_identity(&self, e: u32) -> Identity {
        let ino = word(&self.map, self.sizes.inos + e as usize * 8);
        if ino == 0 {
            return Identity::default();
        }
        let dev = small(&self.map, self.sizes.devs + self.parent(e as usize) as usize * 4);
        let changed = word(&self.map, self.sizes.stamps + e as usize * 8);
        Identity { ino, dev, changed, links: self.sizes.linked.get(&e).copied().unwrap_or(1) }
    }
    pub fn total(&self, e: u32) -> Total {
        if self.kind(e as usize) & 3 != KIND_DIR {
            return Total { bytes: self.size_of(e as usize), partial: false };
        }
        self.dir_of(e).map_or(Total { bytes: 0, partial: true }, |d| self.dir_total(d))
    }
}
#[derive(Default)]
struct Group {
    files: BTreeSet<Vec<u8>>,
    size: u64,
}
#[derive(Default, Clone)]
pub struct Delta {
    // Keyed by directory entry, so the hot result path needs no pathname.
    changes: HashMap<u32, i128>,
    added: HashMap<Vec<u8>, i128>,
    // A write to one alias updates all indexed aliases immediately.
    file_sizes: HashMap<u32, u64>,
    over_sizes: HashMap<Vec<u8>, u64>,
    // Partial counts are independent of logical byte changes. A previously
    // unavailable branch can become readable without a complete rebuild.
    incomplete: HashMap<u32, usize>,
    unlisted: HashMap<Vec<u8>, usize>,
}
impl Delta {
    pub fn read(&self, b: &Index, e: u32) -> Total {
        if b.kind(e as usize) & 3 != KIND_DIR {
            return Total { bytes: self.file_sizes.get(&e).copied().unwrap_or_else(|| b.size_of(e as usize)), partial: false };
        }
        let mut total = b.total(e);
        total.partial = self.incomplete.contains_key(&e) || b.kind(e as usize) & FLAG_MOUNT != 0;
        total.bytes = (total.bytes as i128 + self.changes.get(&e).copied().unwrap_or(0)).clamp(0, u64::MAX as i128) as u64;
        total
    }
    pub fn overlay(&self, b: &Index, path: &[u8], size: u64, kind: u8) -> Total {
        if kind & 3 != KIND_DIR {
            return Total { bytes: self.over_sizes.get(path).copied().unwrap_or(size), partial: false };
        }
        let mut t = b.lookup(path).filter(|&e| b.kind(e as usize) & 3 == KIND_DIR).map_or(Total::default(), |e| self.read(b, e));
        t.bytes = (t.bytes as i128 + self.added.get(path).copied().unwrap_or(0)).clamp(0, u64::MAX as i128) as u64;
        t.partial |= kind & FLAG_MOUNT != 0 || self.unlisted.contains_key(path);
        t
    }
}
#[derive(Default)]
pub struct Ledger {
    pub delta: Arc<Delta>,
    groups: HashMap<Key, Group>,
    issues: BTreeSet<Vec<u8>>,
    base_links: HashMap<Key, Vec<u32>>,
}
fn ancestors(p: &[u8]) -> impl Iterator<Item = &[u8]> {
    p.iter().enumerate().rev().filter(|&(_, &v)| v == b'/').map(|(i, _)| &p[..i.max(1)])
}
fn adjust(d: &mut Delta, b: &Index, p: &[u8], v: i128) {
    if let Some(e) = b.lookup(p).filter(|&e| b.kind(e as usize) & 3 == KIND_DIR) {
        let t = d.changes.entry(e).or_default();
        *t += v;
        if *t == 0 {
            d.changes.remove(&e);
        }
    } else {
        let t = d.added.entry(p.to_vec()).or_default();
        *t += v;
        if *t == 0 {
            d.added.remove(p);
        }
    }
}
fn apply_group(d: &mut Delta, b: &Index, g: &Group, sign: i128) {
    let mut seen = HashSet::new();
    for file in &g.files {
        for p in ancestors(file) {
            if !seen.insert(p) {
                break;
            }
            adjust(d, b, p, sign * g.size as i128)
        }
    }
}
impl Ledger {
    pub fn new(b: &Index) -> Self {
        let mut s = Self::default();
        for &e in b.sizes.linked.keys() {
            s.base_links.entry(b.file_identity(e).key()).or_default().push(e)
        }
        let mut path = Vec::new();
        for &i in &b.sizes.incomplete {
            b.path(i as usize, &mut path);
            s.mark(b, &path, true)
        }
        s
    }
    pub fn partial(&self, path: &[u8]) -> bool {
        self.issues.contains(path)
    }
    pub fn mark(&mut self, b: &Index, path: &[u8], partial: bool) {
        if partial {
            if !self.issues.insert(path.to_vec()) {
                return;
            }
        } else if !self.issues.remove(path) {
            return;
        }
        let d = Arc::make_mut(&mut self.delta);
        for p in std::iter::once(path).chain(ancestors(path).filter(|&p| p != path)) {
            if let Some(e) = b.lookup(p).filter(|&e| b.kind(e as usize) & 3 == KIND_DIR) {
                let count = d.incomplete.entry(e).or_default();
                if partial {
                    *count += 1
                } else {
                    *count = count.saturating_sub(1)
                }
                if *count == 0 {
                    d.incomplete.remove(&e);
                }
            } else {
                let count = d.unlisted.entry(p.to_vec()).or_default();
                if partial {
                    *count += 1
                } else {
                    *count = count.saturating_sub(1)
                }
                if *count == 0 {
                    d.unlisted.remove(p);
                }
            }
        }
    }
    pub fn clear_tree(&mut self, b: &Index, path: &[u8], lo: &[u8], hi: &[u8]) {
        if self.issues.is_empty() {
            return;
        }
        self.mark(b, path, false);
        let keys: Vec<_> = self.issues.range::<[u8], _>((std::ops::Bound::Included(lo), std::ops::Bound::Excluded(hi))).cloned().collect();
        for p in keys {
            self.mark(b, &p, false)
        }
    }
    pub fn file_changed(&self) -> bool {
        !self.delta.file_sizes.is_empty()
    }
    pub fn change(&mut self, b: &Index, dead: &[u64], over: &BTreeMap<Vec<u8>, crate::live::OEnt>, path: &[u8], file: (Identity, u64), add: bool) {
        let (id, size) = file;
        let d = Arc::make_mut(&mut self.delta);
        let key = id.key();
        if !id.linked() && !self.base_links.contains_key(&key) && !self.groups.contains_key(&key) {
            let v = if add { size as i128 } else { -(size as i128) };
            for p in ancestors(path) {
                adjust(d, b, p, v)
            }
            return;
        }
        let g = self.groups.entry(key).or_insert_with(|| {
            let mut g = Group::default();
            let mut insert = |e: u32| {
                if dead[e as usize / 64] & (1 << (e % 64)) != 0 {
                    return;
                }
                let mut p = Vec::new();
                b.path(e as usize, &mut p);
                g.size = b.size_of(e as usize);
                g.files.insert(p);
            };
            if let Some(known) = self.base_links.get(&key) {
                for &e in known {
                    insert(e)
                }
            } else {
                // A first-ever hard link can leave the source directory
                // untouched. Resolve its old single occurrence once.
                let start = b.sizes.inos;
                for (i, c) in b.map[start..start + b.n * 8].as_chunks::<8>().0.iter().enumerate() {
                    if word(c, 0) == id.ino && b.file_identity(i as u32).dev == id.dev {
                        insert(i as u32)
                    }
                }
            }
            for (p, e) in over {
                if (!add || p != path) && e.identity.key() == key {
                    g.size = e.size;
                    g.files.insert(p.clone());
                }
            }
            g
        });
        apply_group(d, b, g, -1);
        if add {
            g.files.insert(path.to_vec());
            g.size = size
        } else {
            g.files.remove(path);
            d.over_sizes.remove(path);
            if let Some(e) = b.lookup(path) {
                d.file_sizes.remove(&e);
            }
        }
        apply_group(d, b, g, 1);
        for p in &g.files {
            if let Some(e) = b.lookup(p) {
                d.file_sizes.insert(e, g.size);
            }
            d.over_sizes.insert(p.clone(), g.size);
        }
    }
    pub fn current(&self, mut id: Identity) -> Identity {
        if let Some(g) = self.groups.get(&id.key()) {
            id.links = g.files.len().max(1) as u32
        }
        id
    }
}
