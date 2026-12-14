//! Interactive literal searches reuse only immutable *base* matches.
//! The live tombstones, selected spans and newly created files are applied
//! afresh on every keystroke. The cache is tied to a single immutable Index.
use super::*;
use std::{collections::VecDeque, sync::Mutex};

const ID_MASK: u32 = (1 << 30) - 1;
const CACHE_BYTES: usize = 12 * 1024 * 1024;
const SLOTS: usize = 16;
#[derive(Default)]
pub(super) struct Recent(Mutex<VecDeque<Arc<Matches>>>);
struct Matches {
    needle: String,
    // Top two bits encode rank (whole, prefix, interior). Sorting the
    // unsigned IDs also gives a stable secondary ordering by entry number.
    ids: Vec<u32>,
}
impl Matches {
    fn bytes(&self) -> usize {
        self.ids.capacity() * 4 + self.needle.capacity()
    }
}
impl Recent {
    fn lookup(&self, needle: &str) -> Option<Arc<Matches>> {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = entries.iter().position(|m| needle == m.needle) {
            let found = entries.remove(i)?;
            entries.push_front(found.clone());
            return Some(found);
        }
        entries.iter().filter(|m| needle.starts_with(&m.needle)).min_by_key(|m| m.ids.len()).cloned()
    }
    fn remember(&self, m: Arc<Matches>) {
        if m.bytes() > CACHE_BYTES / 2 {
            return;
        }
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.retain(|x| x.needle != m.needle);
        let mut bytes = q.iter().map(|m| m.bytes()).sum::<usize>() + m.bytes();
        while q.len() >= SLOTS || bytes > CACHE_BYTES {
            let Some(old) = q.pop_back() else { break };
            bytes -= old.bytes()
        }
        q.push_front(m);
    }
}
impl Bank {
    #[inline]
    pub(super) fn key(&self, k: usize) -> &[u8] {
        let b = &self.blocks[k / 16384];
        let j = k % 16384;
        &b.bytes[b.starts[j] as usize..b.starts[j + 1] as usize - 1]
    }
}
#[inline]
pub(super) fn rank(name: &[u8], q: &[u8]) -> u32 {
    if name.len() == q.len() {
        0
    } else if name.starts_with(q) {
        1 << 30
    } else {
        2 << 30
    }
}
fn find(base: &Arc<Index>, bank: Option<&Bank>, t: &Text, cancel: &Cancel) -> Result<Arc<Matches>, String> {
    let q = &t.literal;
    let state = probe::current(base);
    let prior = state.recent.lookup(q);
    let batches = if let Some(prev) = prior
        && (prev.needle == *q || prev.ids.len() <= 65_536.min(base.u / 9))
    {
        if prev.needle == *q {
            return Ok(prev);
        }
        let f = memchr::memmem::Finder::new(q.as_bytes());
        let narrow = |ids: &[u32]| {
            let mut hits = Batch::default();
            for &x in ids {
                if cancel.stale() {
                    break;
                }
                let i = x & ID_MASK;
                probe::with_key(base, bank, base.ent_name(i as usize) as usize, |key| {
                    if f.find(key).is_some() {
                        hits.ids.push(i | rank(key, q.as_bytes()))
                    }
                })
            }
            hits
        };
        if prev.ids.len() <= 2048 { vec![narrow(&prev.ids)] } else { prev.ids.par_chunks(2048).map(narrow).collect() }
    } else if let Some(batches) = state.hits(base, bank, q.as_bytes(), cancel) {
        batches
    } else if let Some(bank) = bank {
        bank_hits(bank, t, cancel, |k, hits| {
            let tag = rank(bank.key(k as usize), q.as_bytes());
            hits.ids.extend(base.ents(k).map(|i| i | tag));
        })
    } else {
        // Skip the duplicate text bank on large indexes. Still retain compact
        // immutable matches, so a refinement can start from its prior hits.
        let bitmap = Bitmap::new(base, t);
        let f = memchr::memmem::Finder::new(q.as_bytes());
        (0..base.words.div_ceil(128))
            .into_par_iter()
            .map(|block| {
                let mut batch = Batch::default();
                let first = block * 128;
                for w in first..(first + 128).min(base.words) {
                    if cancel.stale() {
                        break;
                    }
                    let mut bits = bitmap.word(w);
                    while bits != 0 {
                        let k = w * 64 + bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        if k >= base.u {
                            continue;
                        }
                        probe::with_key(base, None, k, |key| {
                            if f.find(key).is_some() {
                                let tag = rank(key, q.as_bytes());
                                batch.ids.extend(base.ents(k as u32).map(|id| id | tag));
                            }
                        })
                    }
                }
                batch
            })
            .collect()
    };
    cancel.check()?;
    let mut ids = Vec::with_capacity(batches.iter().map(|b| b.ids.len()).sum());
    for b in batches {
        ids.extend(b.ids)
    }
    if ids.len() >= 131072 {
        ids.par_sort_unstable()
    } else {
        ids.sort_unstable()
    }
    cancel.check()?;
    let found = Arc::new(Matches { needle: q.clone(), ids });
    state.recent.remember(found.clone());
    Ok(found)
}

pub(super) fn ranked(c: &Catalog, p: &Plan, r: &Request) -> Option<Result<Vec<u32>, String>> {
    if !p.expr.simple || r.opt.sort != Sort::Rank || !p.dups.is_empty() {
        return None;
    }
    let t = p.expr.seed.as_ref()?;
    if !usable(t) || t.f.prefix || t.f.suffix || t.f.whole || t.f.path {
        return None;
    }
    let base = c.base.as_ref()?;
    if base.n > ID_MASK as usize {
        return None;
    }
    let bank = bank(base);
    let m = match find(base, bank.as_deref(), t, &r.cancel) {
        Ok(m) => m,
        Err(e) => return Some(Err(e)),
    };
    let mut extra: [Vec<u32>; 3] = Default::default();
    for (i, row) in c.extra.iter().enumerate() {
        if i % 512 == 0 && r.cancel.stale() {
            return Some(r.cancel.check().map(|_| vec![]));
        }
        let name = row.name();
        if t.yes(name) {
            let key = fold(name, &t.f);
            let band = rank(key.as_bytes(), t.literal.as_bytes()) >> 30;
            extra[band as usize].push(c.offset + i as u32);
        }
    }
    let mut ids = Vec::with_capacity(m.ids.len() + extra.iter().map(Vec::len).sum::<usize>());
    // For sparse hits it costs less to test each ID than to visit every
    // tombstone word in a multi-million-entry live catalog.
    let unrestricted = m.ids.len() > c.dead.len() / 8
        && matches!(&*c.spans,[a] if a.start==1 && a.end==c.offset)
        && c.dead.iter().all(|&x| x == 0);
    let mut start = 0;
    for (band, tail) in extra.iter_mut().enumerate() {
        let end = m.ids.partition_point(|&id| (id >> 30) as usize <= band);
        let part = &m.ids[start..end];
        if unrestricted {
            // Empty root names cannot match a nonempty literal.
            ids.extend(part.iter().map(|v| v & ID_MASK));
        } else {
            ids.extend(part.iter().map(|v| v & ID_MASK).filter(|&id| c.valid(id)));
        }
        ids.append(tail);
        start = end;
    }
    if r.opt.reverse {
        ids.reverse()
    }
    if r.opt.folders_first {
        ids.sort_by_key(|&id| c.kind(id) & 3 != 1)
    }
    Some(Ok(ids))
}
