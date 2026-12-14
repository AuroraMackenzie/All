//! One query interface for literal, fuzzy and content search. Rows hold
//! compact IDs into immutable snapshots, even during live index updates.
use all_locale::tr;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
    time::Instant,
};
#[path = "broad.rs"]
mod broad;
pub use broad::ResultIds;
#[path = "columns.rs"]
mod columns;
#[path = "literal.rs"]
mod literal;
#[path = "probe.rs"]
mod probe;
use crate::{
    catalog::{Catalog, Item, Row, ext},
    config::{Mode, Options, Runs, Sort},
    matcher::{Text, fold},
    query::{Dup, Plan},
    server::Ctx,
};
use fsearch::index::{BM_DOUBLE, BM_FIRST, BM_SECOND, Index};
use rayon::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub use fsearch::Cancel;
#[derive(Clone, Default)]
pub struct Request {
    pub query: String,
    pub opt: Options,
    pub filters: BTreeMap<String, String>,
    pub runs: Arc<Runs>,
    pub cancel: Cancel,
    pub offline: Option<Arc<Catalog>>,
    pub max: usize,
}
#[derive(Clone)]
pub struct Results {
    pub catalog: Arc<Catalog>,
    pub ids: ResultIds,
    pub snippets: HashMap<u32, (usize, String)>,
    pub micros: u128,
    pub source: String,
    pub more: bool,
}
impl Default for Results {
    fn default() -> Self {
        Self {
            catalog: Arc::new(Catalog::rows(vec![])),
            ids: ResultIds::default(),
            snippets: HashMap::new(),
            micros: 0,
            source: String::new(),
            more: false,
        }
    }
}
impl Results {
    pub fn row(&self, i: usize) -> Option<Row> {
        let id = self.ids.get(i)?;
        Some(self.materialize(id))
    }
    fn materialize(&self, id: u32) -> Row {
        let mut row = self.catalog.row(id);
        if let Some((line, t)) = self.snippets.get(&id) {
            row.line = *line;
            row.detail = t.clone()
        }
        row
    }
    pub fn rows(&self) -> impl Iterator<Item = Row> + '_ {
        self.ids.iter().map(|id| self.materialize(id))
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

#[derive(Default)]
struct Batch {
    ids: Vec<u32>,
    snippet: Vec<(u32, (usize, String))>,
}
struct Bitmap<'a> {
    pairs: Vec<(&'a [u64], &'a [u64])>,
    double: Vec<&'a [u64]>,
    utf: (&'a [u64], &'a [u64]),
}
impl<'a> Bitmap<'a> {
    fn new(b: &'a Index, t: &Text) -> Self {
        let s = t.literal.as_bytes();
        let (once, twice) = (fsearch::index::char_mask(s), fsearch::index::doubled(s));
        let mut bits = (0..41).filter(|k| once & (1 << k) != 0).collect::<Vec<usize>>();
        let counts = b.class_counts();
        bits.sort_by_key(|k| counts[*k]);
        let pair = |k| (b.bitmap(BM_FIRST + k), b.bitmap(BM_SECOND + k));
        let pairs = bits.iter().copied().map(pair).collect();
        let double = bits.iter().filter(|&&k| twice & (1 << k) != 0).map(|&k| b.bitmap(BM_DOUBLE + k)).collect();
        Self { pairs, double, utf: pair(39) }
    }
    #[inline]
    fn word(&self, w: usize) -> u64 {
        // Folding may create bytes the original name did not contain
        // (e.g. ß -> ss). Include the Unicode lane, then verify normally.
        let utf = self.utf.0[w] | self.utf.1[w];
        let mut candidates = !0u64;
        for (a, b) in &self.pairs {
            candidates &= a[w] | b[w];
            if candidates == 0 {
                return utf;
            }
        }
        for x in &self.double {
            candidates &= x[w];
        }
        candidates | utf
    }
}
fn accept(c: &Catalog, id: u32, name: &str, p: &Plan, r: &Request, b: &mut Batch) {
    let row = Item::new(c, id, name, &r.runs, &r.cancel);
    if (p.expr.check)(&row) {
        b.ids.push(id);
        if let Some(s) = row.snippet.into_inner() {
            b.snippet.push((id, s))
        }
    }
}
/// Full independent scan for validation, offline catalogs and predicates
/// with no mandatory filename literal (for example disjunctions).
fn scan(c: &Catalog, p: &Plan, r: &Request, from: usize, to: usize) -> Vec<Batch> {
    if to <= from {
        return Vec::new();
    }
    let chunk = if p.expr.cost >= 12 { 24 } else { 8192 };
    let worker = |i: usize| {
        let mut batch = Batch::default();
        let a = from + i * chunk;
        for j in a..(a + chunk).min(to) {
            let id = j as u32;
            if r.cancel.stale() {
                break;
            }
            if c.valid(id) {
                c.with_name(id, |name| accept(c, id, name, p, r, &mut batch))
            }
        }
        batch
    };
    if to - from <= chunk {
        return vec![worker(0)];
    }
    (0..(to - from).div_ceil(chunk)).into_par_iter().map(worker).collect()
}

// Once per immutable mmap, not once per keystroke. Chunk-local offsets
// stay 32-bit even for huge catalogs. A separator cannot occur in a path.
struct Block {
    first: u32,
    starts: Vec<u32>,
    bytes: Vec<u8>,
}
struct Bank {
    blocks: Vec<Block>,
}
fn bank(b: &Arc<Index>) -> Option<Arc<Bank>> {
    let state = probe::current(b);
    if let Some(names) = state.bank.get() {
        return names.clone();
    }
    // A one-off CLI invocation should not build a large second index. A
    // search arriving during preparation can still use the packed bitmaps.
    if b.u > 9_000_000
        || b.names().len() + b.u * 5 > 240 * 1024 * 1024
        || state.building.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        return None;
    }
    state.bank.get_or_init(|| make_bank(b)).clone()
}
fn make_bank(b: &Index) -> Option<Arc<Bank>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let limit = (probe::memory() / 28).clamp(96 * 1024 * 1024, 768 * 1024 * 1024);
    if b.names().len() + b.u * 5 > limit || b.u > 32_000_000 {
        return None;
    }
    let remaining = AtomicUsize::new(limit);
    let blocks = (0..b.u.div_ceil(16384))
        .into_par_iter()
        .map(|j| {
            let first = j * 16384;
            let end = b.u.min(first + 16384);
            let mut starts = Vec::with_capacity(end - first + 1);
            let mut bytes = Vec::with_capacity(22 * (end - first));
            let f = crate::matcher::Flags::default();
            for k in first..end {
                starts.push(bytes.len() as u32);
                let n = b.uname(k as u32);
                if n.is_ascii() {
                    let at = bytes.len();
                    bytes.extend_from_slice(&n);
                    bytes[at..].make_ascii_lowercase()
                } else {
                    bytes.extend_from_slice(fold(&String::from_utf8_lossy(&n), &f).as_bytes())
                }
                bytes.push(0);
            }
            starts.push(bytes.len() as u32);
            let cost = bytes.len() + starts.len() * 4;
            remaining.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(cost)).ok()?;
            bytes.shrink_to_fit();
            Some(Block { first: first as u32, starts, bytes })
        })
        .collect::<Option<Vec<_>>>()?;

    Some(Arc::new(Bank { blocks }))
}
/// Storage occupied by normalized keys and their offsets, excluding
/// derived posting lists and the compressed base index.
pub fn prepared_name_bytes(b: &Arc<Index>) -> usize {
    probe::current(b)
        .bank
        .get()
        .and_then(|v| v.as_ref())
        .map_or(0, |bank| bank.blocks.iter().map(|p| p.bytes.capacity() + p.starts.capacity() * 4).sum())
}
/// Warm the optional immutable accelerators, as the app does in the background.
/// Return the storage used by sparse postings (zero when out of budget).
pub fn prepare(b: &Arc<Index>) -> usize {
    let state = probe::current(b);
    state.building.store(true, std::sync::atomic::Ordering::Relaxed);
    let names = state.bank.get_or_init(|| make_bank(b));
    b.prepare_directory_ranks();
    if b.n > 10_000_000 {
        state.folder_mask.get_or_init(|| columns::directory_mask(b));
    } else {
        let _ = columns::columns(b);
    }
    state.filters.get_or_init(|| broad::Masks::build(b));
    state.prime(b, names.as_deref())
}
pub fn prime(cx: &Ctx) {
    if let Ok(b) = cx.engine.inspect(|l| l.base.clone()) {
        prepare(&b);
    }
}
fn usable(t: &Text) -> bool {
    !(t.f.case
        || t.f.no_punct
        || t.f.no_space
        || t.f.regex
        || t.f.accents
        || t.f.word
        || t.rx.is_some()
        || t.literal.is_empty()
        || t.literal.contains('\0'))
}
fn bank_hits(bank: &Bank, t: &Text, cancel: &Cancel, visit: impl Fn(u32, &mut Batch) + Sync) -> Vec<Batch> {
    let finder = memchr::memmem::Finder::new(t.literal.as_bytes());
    let worker = |block: &Block| {
        let mut batch = Batch::default();
        if cancel.stale() {
            return batch;
        }
        let mut floor = 0;
        let mut slot = 0;
        for pos in finder.find_iter(&block.bytes) {
            if pos < floor {
                continue;
            }
            if cancel.stale() {
                break;
            }
            let a = &block.starts;
            if (a[(slot + 8).min(a.len() - 1)] as usize) <= pos {
                slot += a[slot..].partition_point(|&x| x as usize <= pos) - 1;
            } else {
                while (a[slot + 1] as usize) <= pos {
                    slot += 1
                }
            }
            let begin = a[slot] as usize;
            let end = a[slot + 1] as usize - 1;
            if (t.f.whole || t.f.prefix) && pos != begin {
                continue;
            }
            if t.f.whole || t.f.suffix {
                // Check the tail itself, since find_iter skips overlapping matches.
                if !block.bytes[begin..end].ends_with(t.literal.as_bytes())
                    || t.f.whole && end - begin != t.literal.len()
                {
                    continue;
                }
            }
            floor = end + 1;
            let name_id = block.first + slot as u32;
            visit(name_id, &mut batch);
        }
        batch
    };
    if bank.blocks.len() <= 3 {
        return bank.blocks.iter().map(worker).collect();
    }
    bank.blocks.par_iter().map(worker).collect()
}
fn bank_scan(c: &Catalog, b: &Index, bank: &Bank, t: &Text, p: &Plan, r: &Request) -> Vec<Batch> {
    let mut bs = bank_hits(bank, t, &r.cancel, |name_id, batch| {
        for id in b.ents(name_id) {
            if !c.valid(id) {
                continue;
            }
            if p.expr.simple {
                batch.ids.push(id)
            } else {
                if r.cancel.stale() {
                    break;
                }
                let name = b.uname(name_id);
                accept(c, id, &String::from_utf8_lossy(&name), p, r, batch)
            }
        }
    });
    bs.extend(scan(c, p, r, c.offset as usize, c.len()));
    bs
}

fn by_name(c: &Catalog, b: &Arc<Index>, p: &Plan, r: &Request, t: &Text) -> Vec<Batch> {
    if usable(t)
        && let Some(cache) = bank(b)
    {
        return bank_scan(c, b, &cache, t, p, r);
    }
    let bm = Bitmap::new(b, t);
    let block = if p.expr.cost >= 12 { 2 } else { 128 };
    let mut batches: Vec<Batch> = (0..b.words.div_ceil(block))
        .into_par_iter()
        .map(|chunk| {
            let mut o = Batch::default();
            let a = chunk * block;
            for w in a..(a + block).min(b.words) {
                if r.cancel.stale() {
                    break;
                }
                let mut word = bm.word(w);
                while word != 0 {
                    let id = w * 64 + word.trailing_zeros() as usize;
                    word &= word - 1;
                    if id >= b.u {
                        continue;
                    }
                    let n = b.uname(id as u32);
                    let name = String::from_utf8_lossy(&n);
                    if !t.yes(&name) {
                        continue;
                    }
                    for j in b.ents(id as u32) {
                        if !c.valid(j) {
                            continue;
                        }
                        if p.expr.simple {
                            o.ids.push(j)
                        } else {
                            if r.cancel.stale() {
                                break;
                            }
                            accept(c, j, &name, p, r, &mut o)
                        }
                    }
                }
            }
            o
        })
        .collect();
    batches.extend(scan(c, p, r, c.offset as usize, c.len()));
    batches
}
fn hash(c: &Catalog, id: u32, cancel: &Cancel) -> Option<Vec<u8>> {
    let r = c.row(id);
    if !r.source.is_empty() || r.kind & 3 != 0 || !crate::allowed(Path::new(&r.path)) {
        return None;
    }
    let mut file = fsearch::content::open_regular(r.path.as_bytes())?;
    let mut state = Sha256::new();
    use std::io::Read;
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        if cancel.stale() {
            return None;
        }
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        state.update(&buffer[..read])
    }
    Some(state.finalize().to_vec())
}
fn duplicates(ids: &mut Vec<u32>, c: &Catalog, dups: &[(Dup, bool)], r: &Request) {
    for &(d, invert) in dups {
        if r.cancel.stale() {
            return;
        }
        let mut sizes = HashMap::<u64, u32>::new();
        if d == Dup::Hash {
            for &id in ids.iter() {
                *sizes.entry(c.size(id)).or_default() += 1
            }
        }
        let keys: Vec<Option<Vec<u8>>> = ids
            .par_iter()
            .map(|&id| {
                if r.cancel.stale() {
                    return None;
                }
                let key = match d {
                    Dup::Size => {
                        if c.kind(id) & 3 == 1 || c.total(id).partial {
                            return None;
                        }
                        c.size(id).to_le_bytes().to_vec()
                    }
                    Dup::Modified => c.modified(id).to_le_bytes().to_vec(),
                    Dup::Created | Dup::Accessed | Dup::Flags => {
                        let mut row = c.row(id);
                        row.stat();
                        let value = match d {
                            Dup::Created => row.created,
                            Dup::Accessed => row.accessed,
                            _ => row.flags() as i64,
                        };
                        if value == 0 {
                            return None;
                        }
                        value.to_le_bytes().to_vec()
                    }
                    Dup::Name | Dup::Stem => c.with_name(id, |s| {
                        let n = if d == Dup::Stem {
                            s.rsplit_once('.').filter(|(a, _)| !a.is_empty()).map_or(s, |v| v.0)
                        } else {
                            s
                        };
                        fold(n, &(&r.opt).into()).into_bytes()
                    }),
                    Dup::Hash => {
                        if sizes.get(&c.size(id)).copied().unwrap_or(0) < 2 {
                            return None;
                        }
                        return hash(c, id, &r.cancel);
                    }
                };
                Some(key)
            })
            .collect();
        let mut counts = HashMap::new();
        for k in keys.iter().flatten() {
            *counts.entry(k).or_insert(0usize) += 1
        }
        let mut it = keys.iter();
        ids.retain(|_| it.next().unwrap().as_ref().is_some_and(|k| counts[k] > 1) != invert);
    }
}
/// Numeric chunks sort by digit count and value, then by leading zeros.
/// No integer conversion, so even identifiers longer than u128 work.
fn natural(s: &str) -> Vec<u8> {
    use unicode_normalization::UnicodeNormalization;
    let text = if s.is_ascii() { s.to_ascii_lowercase() } else { s.nfc().flat_map(char::to_lowercase).collect() };
    let b = text.as_bytes();
    if !b.iter().any(u8::is_ascii_digit) {
        return text.into_bytes();
    }
    let mut key = Vec::with_capacity(b.len() + 18);
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            key.push(b[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i] == b'0' {
            i += 1
        }
        let significant = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1
        }
        key.push(b'0');
        key.extend(((i - significant) as u32).to_be_bytes());
        key.extend(&b[significant..i]);
        key.extend(((significant - start) as u32).to_be_bytes())
    }
    key
}
fn sort(out: &mut Results, r: &Request, seed: Option<&Text>) {
    let c = &out.catalog;
    let o = &r.opt;
    let ids = &mut out.ids.ordered;
    match o.sort {
        Sort::Rank => {
            // Rank direct literal matches without building a path for each.
            if let Some(t) = seed.filter(|m| !m.literal.is_empty()) {
                let cache = if usable(t) { c.base.as_ref().and_then(bank) } else { None };
                let mut groups: [Vec<u32>; 3] = Default::default();
                for &id in ids.iter() {
                    let band = if let Some(bank) = &cache
                        && id < c.offset
                    {
                        let k = c.base.as_ref().unwrap().ent_name(id as usize) as usize;
                        let block = &bank.blocks[k / 16384];
                        let j = k % 16384;
                        let key = &block.bytes[block.starts[j] as usize..block.starts[j + 1] as usize - 1];
                        if key.starts_with(t.literal.as_bytes()) {
                            if key.len() == t.literal.len() { 0 } else { 1 }
                        } else {
                            2
                        }
                    } else {
                        c.with_name(id, |s| {
                            let a = s.as_bytes();
                            let b = t.literal.as_bytes();
                            if a.get(..b.len()).is_some_and(|p| p.eq_ignore_ascii_case(b)) {
                                if a.len() == b.len() { 0 } else { 1 }
                            } else if !s.is_ascii() {
                                let n = fold(s, &t.f);
                                if n == t.literal {
                                    0
                                } else if n.starts_with(&t.literal) {
                                    1
                                } else {
                                    2
                                }
                            } else {
                                2
                            }
                        })
                    };
                    groups[band].push(id)
                }
                ids.clear();
                for g in &mut groups {
                    g.sort_unstable();
                    ids.append(g)
                }
            }
        }
        Sort::Name => ids.par_sort_by_cached_key(|&id| c.with_name(id, natural)),
        Sort::Extension => ids.par_sort_by_cached_key(|&id| c.with_name(id, |s| ext(s).to_lowercase())),
        Sort::Path => ids.par_sort_by_cached_key(|&id| natural(&c.path(id))),
        Sort::Size => ids.par_sort_by_cached_key(|&id| c.size(id)),
        Sort::Modified => ids.par_sort_by_cached_key(|&id| c.modified(id)),
        Sort::Created => ids.par_sort_by_cached_key(|&id| {
            let mut v = c.row(id);
            v.stat();
            v.created
        }),
        Sort::Runs | Sort::LastRun => ids.par_sort_by_cached_key(|&id| {
            r.runs.get(&c.path(id)).map_or(0, |v| if o.sort == Sort::Runs { v.count } else { v.last as u64 })
        }),
    }
    if o.reverse {
        ids.reverse()
    }
    if o.folders_first {
        ids.sort_by_key(|&id| c.kind(id) & 3 != 1)
    }
}
pub fn exact(c: Arc<Catalog>, p: &Plan, r: &Request, fast: bool) -> Result<Results, String> {
    let timer = Instant::now();
    r.cancel.check()?;
    let mut out = Results {
        catalog: c.clone(),
        source: if r.offline.is_some() { tr!(FileList) } else { tr!(NameIndex) }.into(),
        ..Results::default()
    };
    if fast && let Some(ids) = broad::select(&c, p, r) {
        r.cancel.check()?;
        out.ids = ids;
        out.micros = timer.elapsed().as_micros();
        return Ok(out);
    }
    let mut ranked = false;
    if fast && let Some(hits) = literal::ranked(&c, p, r) {
        out.ids.ordered = hits?;
        ranked = true;
    } else if fast && let Some(ids) = columns::folders(&c, p, r) {
        out.ids.ordered = ids;
    } else if fast && matches!(p.expr.indexed, Some(crate::query::Indexed::Every)) && c.base.is_some() {
        for range in &c.spans {
            out.ids.ordered.extend(range.clone().filter(|id| c.valid(*id)))
        }
        out.ids.ordered.extend(c.offset..c.len() as u32)
    } else {
        let batches = if fast && let Some(batches) = columns::evaluate(&c, p, r) {
            batches
        } else if let (true, Some(t), Some(b)) = (fast, &p.expr.seed, &c.base) {
            by_name(&c, b, p, r, t)
        } else {
            scan(&c, p, r, 0, c.len())
        };
        out.ids.ordered.reserve(batches.iter().map(|b| b.ids.len()).sum());
        for b in batches {
            out.ids.ordered.extend(b.ids);
            out.snippets.extend(b.snippet)
        }
    }
    r.cancel.check()?;
    duplicates(&mut out.ids.ordered, &c, &p.dups, r);
    r.cancel.check()?;
    if !ranked {
        sort(&mut out, r, p.expr.seed.as_ref())
    }
    if let Some(n) = p.limit {
        out.ids.ordered.truncate(n)
    }
    if r.max > 0 && out.ids.len() > r.max {
        out.more = true;
        out.ids.ordered.truncate(r.max)
    }
    r.cancel.check()?;
    out.micros = timer.elapsed().as_micros();
    Ok(out)
}

fn string(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
pub fn execute(cx: &Ctx, r: &Request) -> Result<Results, String> {
    let t = Instant::now();
    let q = r.query.trim();
    r.cancel.check()?;
    let via_agent =
        q.split_whitespace().any(|w| ["grep:", "sym:", "symbol:", "git:", "!git:"].iter().any(|k| w.starts_with(k)));
    if r.opt.mode == Mode::Exact && !via_agent || r.offline.is_some() {
        let p = Plan::parse(q, &r.opt, &r.filters)?;
        let c = if let Some(c) = &r.offline { c.clone() } else { cx.snapshot()? };
        let mut result = exact(c, &p, r, true)?;
        result.micros = t.elapsed().as_micros();
        return Ok(result);
    }
    let mut query = if r.opt.mode == Mode::Content { String::new() } else { q.to_owned() };
    if q.is_empty() && r.opt.mode == Mode::Content {
        return Ok(Results { source: tr!(ContentEmpty).into(), ..Default::default() });
    }
    let custom = r.filters.get(&r.opt.filter);
    if let Some(filter) = custom {
        query.push(' ');
        query.push_str(filter)
    }
    let limit = r.max.max(1);
    let set_limit = q.split_whitespace().find_map(|w| w.strip_prefix("limit:")?.parse::<usize>().ok());
    let limit = set_limit.unwrap_or(if r.max == 0 { 1000 } else { limit }).min(1_000_000);
    let dir = r.opt.within.as_deref().unwrap_or_else(|| Path::new(cx.engine.home()));
    let mut v = json!({"q":query,"cwd":dir,"limit":limit+1});
    // UI constraints are independent AND conditions, never another term
    // inside the user's OR list of extensions. Apply before pagination.
    if custom.is_none() && !r.opt.filter.is_empty() {
        v["category"] = json!(r.opt.filter);
    }
    if r.opt.hide_hidden {
        v["hide_hidden"] = json!(true);
    }
    if let Some(dir) = &r.opt.within {
        v["in"] = json!(dir)
    }
    if r.max > 1000 || r.max == 0 {
        v["budget_ms"] = json!(0)
    }
    if r.opt.mode == Mode::Content {
        v["per_file"] = json!(1);
        v["op"] = json!("grep");
        let pattern = if r.opt.word {
            let literal = if r.opt.regex { q.to_owned() } else { regex::escape(q) };
            format!(r"\b(?:{literal})\b")
        } else {
            q.to_owned()
        };
        v["pattern"] = json!(pattern);
        v["mode"] = json!(if r.opt.regex || r.opt.word { "regex" } else { "literal" });
        v["case"] = json!(if r.opt.case { "sensitive" } else { "insensitive" });
    } else if !q.contains("grep:")
        && !q.contains("regex:")
        && !q.contains("content:")
        && !q.contains("sym:")
        && !q.contains("symbol:")
    {
        v["boost"] = json!(true)
    }
    let result = cx.request_with_cancel(&v, Some(&r.cancel))?;
    r.cancel.check()?;
    let mut rows = Vec::new();
    for h in result["hits"].as_array().into_iter().flatten() {
        let path = string(h, "path");
        if !crate::allowed(Path::new(&path)) || fsearch::roots::paths().iter().any(|p| p == path.as_bytes()) {
            continue;
        }
        let kind = match h["kind"].as_str() {
            Some("dir") => 1,
            Some("link") => 2,
            _ => 0,
        };
        let total = cx
            .engine
            .total_for(path.as_bytes())
            .unwrap_or(fsearch::sizes::Total { bytes: h["size"].as_u64().unwrap_or_default(), partial: kind == 1 });
        rows.push(Row {
            path,
            kind,
            size: total.bytes,
            partial: total.partial,
            modified: h["mtime"].as_i64().unwrap_or_default(),
            score: h["score"].as_i64().unwrap_or_default() as i32,
            detail: string(h, "git"),
            ..Default::default()
        })
    }
    for file in result["files"].as_array().into_iter().flatten() {
        let path = string(file, "path");
        if !crate::allowed(Path::new(&path)) {
            continue;
        }
        let m = &file["matches"][0];
        let mut row = Row {
            path,
            line: m["line"].as_u64().unwrap_or_default() as usize,
            detail: string(m, "text").trim().chars().take(300).collect(),
            ..Default::default()
        };
        row.stat();
        rows.push(row)
    }
    let more = rows.len() > limit || result["next"].as_u64().is_some() || result["complete"] == false;
    rows.truncate(limit);
    let mut out = Results {
        ids: (0..rows.len() as u32).collect(),
        catalog: Arc::new(Catalog::rows(rows)),
        source: match result["source"].as_str() {
            Some("index") => tr!(ContentIndex),
            Some("scan") => tr!(ContentScan),
            _ => "FSearch",
        }
        .into(),
        more,
        ..Default::default()
    };
    sort(&mut out, r, None);
    out.micros = t.elapsed().as_micros();
    Ok(out)
}
