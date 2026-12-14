//! Sparse substring postings for long, previously unseen filename queries.
//!
//! For every 8-byte window retain the minimum hash among its five 4-grams.
//! A literal present in a folded filename shares every such window with it.
//! Intersect the two rarest distinct buckets when possible. Hash
//! collisions only add candidates; we check the entire folded name below.
//! Per-page 16-bit slots preserve full IDs, including indexes past 2^24.
use super::*;
use std::sync::{
    Mutex, OnceLock, Weak,
    atomic::{AtomicUsize, Ordering},
};

const PAGE: usize = 1 << 16;
const SLOTS: usize = 1 << 15;
const WIDTH: usize = 8;
const MIB: usize = 1024 * 1024;
#[derive(Default)]
pub(super) struct State {
    pub(super) recent: literal::Recent,
    pub(super) bank: OnceLock<Option<Arc<Bank>>>,
    pub(super) building: std::sync::atomic::AtomicBool,
    pub(super) filters: OnceLock<Option<broad::Masks>>,
    pub(super) folder_mask: OnceLock<Vec<u64>>,
    data: OnceLock<Option<Postings>>,
}
type Current = Option<(Weak<Index>, Arc<State>)>;
static CURRENT: Mutex<Current> = Mutex::new(None);
pub(super) fn current(b: &Arc<Index>) -> Arc<State> {
    let mut guard = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let ptr = Arc::downgrade(b);
    if let Some((other, state)) = &*guard
        && ptr.ptr_eq(other)
    {
        return state.clone();
    }
    let state = Arc::new(State::default());
    *guard = Some((ptr, state.clone()));
    state
}
struct Postings {
    pages: Vec<Page>,
    frequency: Box<[u32]>,
    bytes: usize,
}
struct Page {
    begin: Box<[u32]>,
    ids: Box<[u16]>,
}
impl Page {
    fn bucket(&self, k: usize) -> &[u16] {
        &self.ids[self.begin[k] as usize..self.begin[k + 1] as usize]
    }
}
#[inline(always)]
fn gram(bytes: &[u8]) -> u32 {
    let val = u32::from_le_bytes(bytes[..4].try_into().unwrap()).wrapping_mul(0x9e3779b1);
    (val ^ (val >> 16)).wrapping_mul(0x85ebca6b)
}
#[inline]
fn visit(key: &[u8], mut f: impl FnMut(usize)) {
    if key.len() < WIDTH {
        return;
    }
    let mut a = gram(key);
    let mut b = gram(&key[1..]);
    let mut c = gram(&key[2..]);
    let mut d = gram(&key[3..]);
    let mut previous = usize::MAX;
    for piece in key[4..].windows(4) {
        let e = gram(piece);
        let k = (a.min(b).min(c.min(d)).min(e) as usize) & (SLOTS - 1);
        if k != previous {
            f(k);
            previous = k
        }
        (a, b, c, d) = (b, c, d, e);
    }
}
/// The same case/diacritic rules apply to a bank key and the mmap fallback.
/// Decode at most one name per call on volumes too large for a full bank.
#[inline]
pub(super) fn with_key<T>(b: &Index, bank: Option<&Bank>, id: usize, f: impl FnOnce(&[u8]) -> T) -> T {
    if let Some(bank) = bank {
        return f(bank.key(id));
    }
    let name = b.uname(id as u32);
    if name.len() <= 256 && name.is_ascii() {
        let mut buf = [0u8; 256];
        let key = &mut buf[..name.len()];
        key.copy_from_slice(&name);
        key.make_ascii_lowercase();
        f(key)
    } else {
        f(fold(&String::from_utf8_lossy(&name), &Default::default()).as_bytes())
    }
}
fn page(b: &Index, bank: Option<&Bank>, n: usize, remaining: &AtomicUsize) -> Option<Page> {
    let start = n * PAGE;
    let end = b.u.min(start + PAGE);
    let mut freq = vec![0u32; SLOTS + 1];
    let mut seen = vec![u32::MAX; SLOTS];
    let mut pairs = Vec::<(u16, u16)>::with_capacity(6 * (end - start));
    for k in start..end {
        if pairs.len() >= 2 * 1024 * 1024 {
            return None;
        }
        let local = (k - start) as u16;
        with_key(b, bank, k, |key| {
            visit(key, |slot| {
                if seen[slot] == local as u32 {
                    return;
                }
                seen[slot] = local as u32;
                freq[slot + 1] += 1;
                pairs.push((slot as u16, local))
            })
        });
    }
    let bytes = freq.len() * 4 + pairs.len() * 2;
    remaining.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_sub(bytes)).ok()?;
    let mut off = 0;
    for x in &mut freq {
        let size = *x;
        *x = off;
        off += size;
    }
    let mut ids = vec![0u16; pairs.len()];
    for (slot, i) in pairs {
        let next = &mut freq[slot as usize + 1];
        ids[*next as usize] = i;
        *next += 1
    }
    Some(Page { begin: freq.into_boxed_slice(), ids: ids.into_boxed_slice() })
}
/// Use a bounded fraction of installed RAM for optional accelerators.
pub(super) fn memory() -> usize {
    let mut physical = 0u64;
    let mut len = std::mem::size_of::<u64>();
    unsafe {
        libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut physical).cast(), &raw mut len, std::ptr::null_mut(), 0);
    }
    physical as usize
}
fn build(b: &Index, bank: Option<&Bank>) -> Option<Postings> {
    if b.u < 32_768 {
        return None;
    }
    let limit = (memory() / 44).clamp(64 * MIB, 448 * MIB);
    if b.u > limit / 12 {
        return None;
    }
    let remaining = AtomicUsize::new(limit - SLOTS * 4);
    let pages: Vec<Page> =
        (0..b.u.div_ceil(PAGE)).into_par_iter().map(|i| page(b, bank, i, &remaining)).collect::<Option<_>>()?;
    let mut counts = vec![0u32; SLOTS];
    for page in &pages {
        for (n, w) in counts.iter_mut().zip(page.begin.windows(2)) {
            *n += w[1] - w[0]
        }
    }
    Some(Postings { pages, frequency: counts.into_boxed_slice(), bytes: limit - remaining.into_inner() })
}
impl State {
    pub(super) fn prime(&self, b: &Index, bank: Option<&Bank>) -> usize {
        self.data.get_or_init(|| build(b, bank)).as_ref().map_or(0, |p| p.bytes)
    }
    pub(super) fn hits(&self, b: &Index, bank: Option<&Bank>, needle: &[u8], cancel: &Cancel) -> Option<Vec<Batch>> {
        // Never wait for preparation on an interactive query.
        let data = self.data.get()?.as_ref()?;
        let mut slot = usize::MAX;
        let mut second = usize::MAX;
        let mut best = u32::MAX;
        visit(needle, |k| {
            if k == slot || k == second {
                return;
            }
            let count = data.frequency[k];
            if count < best {
                second = slot;
                best = count;
                slot = k
            } else if second == usize::MAX || count < data.frequency[second] {
                second = k
            }
        });
        if best == 0 {
            return Some(Vec::new());
        }
        if best == u32::MAX || (bank.is_some() && best as usize > b.u / 30) {
            return None;
        }
        let pair = second != usize::MAX;
        let finder = memchr::memmem::Finder::new(needle);
        let page = |(n, page): (usize, &Page)| {
            let mut batch = Batch::default();
            let bucket = page.bucket(slot);
            let mut rest = if pair { page.bucket(second) } else { &[] };
            let skewed = rest.len() > bucket.len() * 10;
            for &x in bucket {
                if cancel.stale() {
                    break;
                }
                if pair {
                    if skewed {
                        rest = &rest[rest.partition_point(|v| *v < x)..];
                    } else {
                        while rest.first().is_some_and(|&v| v < x) {
                            rest = &rest[1..];
                        }
                    }
                    let Some((&v, tail)) = rest.split_first() else { break };
                    if v != x {
                        continue;
                    }
                    rest = tail;
                }
                let k = n * PAGE + x as usize;
                with_key(b, bank, k, |key| {
                    if finder.find(key).is_some() {
                        let tag = literal::rank(key, needle);
                        batch.ids.extend(b.ents(k as u32).map(|id| id | tag))
                    }
                })
            }
            batch
        };
        Some(if best < if pair { 8500 } else { 720 } {
            data.pages.iter().enumerate().map(page).collect()
        } else {
            data.pages.par_iter().enumerate().map(page).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_full_window_survives_repetition_and_boundaries() {
        let mut bytes: Vec<u8> = (0..=255).collect();
        bytes.extend_from_slice(b"abcabcabcabcabcabc-aaaaaaaaaaAZ0123456789");
        let mut all = vec![];
        visit(&bytes, |k| all.push(k));
        for i in 0..bytes.len() {
            for n in 8..=25.min(bytes.len() - i) {
                let mut any = false;
                visit(&bytes[i..i + n], |k| {
                    assert!(all.contains(&k));
                    any = true
                });
                assert!(any)
            }
        }
    }
}
