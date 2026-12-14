//! Compact query results. Filter two packed columns, count matches in the
//! same pass, then build prefix counts so AppKit can resolve any visible row.
//! All positions are entry IDs. No expansion to a Vec of millions of IDs is
//! needed for a broad query. See docs/Algorithms.md for sources and limits.
use rayon::prelude::*;
const WORDS: usize = 32;
const PAGE: usize = 16384;

#[derive(Clone, Default)]
pub struct Selection {
    words: Vec<u64>,
    before: Vec<u32>,
    count: u32,
}

// Reuse one unshared result buffer across searches. All words and prefix
// counters are overwritten on every pass, including the last partial block.
// No query strings, file paths or file contents are held here.
type Storage = (Vec<u64>, Vec<u32>);
static SPARE: std::sync::Mutex<Option<Storage>> = std::sync::Mutex::new(None);
impl Drop for Selection {
    fn drop(&mut self) {
        if self.words.capacity() < 4096 || self.words.capacity() > 4_194_304 {
            return;
        }
        if let Ok(mut slot) = SPARE.try_lock() {
            *slot = Some((std::mem::take(&mut self.words), std::mem::take(&mut self.before)));
        }
    }
}
#[inline]
fn combine<const NOT: bool>(a: u64, b: u64) -> u64 {
    a & if NOT { !b } else { b }
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn block<const NOT: bool>(dst: &mut [u64], a: &[u64], b: &[u64]) -> u32 {
    use std::arch::aarch64::*;
    // 16 vectors, each lane adds at most 8 bits. The maximum partial
    // sum is 128, so all additions fit in u8. The final reduction widens.
    assert!(dst.len() == WORDS && a.len() == WORDS && b.len() == WORDS);
    unsafe {
        let mut acc = vdupq_n_u8(0);
        for i in (0..WORDS).step_by(2) {
            let x = vld1q_u64(a.as_ptr().add(i));
            let y = vld1q_u64(b.as_ptr().add(i));
            let z = if NOT { vbicq_u64(x, y) } else { vandq_u64(x, y) };
            vst1q_u64(dst.as_mut_ptr().add(i), z);
            acc = vaddq_u8(acc, vcntq_u8(vreinterpretq_u8_u64(z)));
        }
        vaddlvq_u8(acc) as u32
    }
}
#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn block<const NOT: bool>(dst: &mut [u64], a: &[u64], b: &[u64]) -> u32 {
    tail::<NOT>(dst, a, b)
}
#[inline]
fn tail<const NOT: bool>(dst: &mut [u64], a: &[u64], b: &[u64]) -> u32 {
    let mut sum = 0;
    for ((out, &x), &y) in dst.iter_mut().zip(a).zip(b) {
        *out = combine::<NOT>(x, y);
        sum += out.count_ones()
    }
    sum
}
#[inline]
fn page<const NOT: bool>(dst: &mut [u64], totals: &mut [u32], a: &[u64], b: &[u64]) {
    for (((out, x), y), n) in dst.chunks_mut(WORDS).zip(a.chunks(WORDS)).zip(b.chunks(WORDS)).zip(totals) {
        *n = if out.len() == WORDS { block::<NOT>(out, x, y) } else { tail::<NOT>(out, x, y) };
    }
}
impl Selection {
    /// Compute rows having the first property and, when invert=true, lacking
    /// the second. Both slices have identical length with zeroed padding.
    pub fn filter(a: &[u64], b: &[u64], invert: bool) -> Self {
        let mut result = Self::default();
        if a.len() >= 4096
            && let Ok(mut slot) = SPARE.try_lock()
            && let Some((words, before)) = slot.take()
        {
            result.words = words;
            result.before = before;
        }
        result.rebuild(a, b, invert);
        result
    }
    pub fn rebuild(&mut self, a: &[u64], b: &[u64], invert: bool) {
        assert_eq!(a.len(), b.len());
        assert!(a.len() <= u32::MAX as usize / 64);
        self.words.resize(a.len(), 0);
        self.before.resize(a.len().div_ceil(WORDS), 0);
        let work = |out: &mut [u64], prefix: &mut [u32], x: &[u64], y: &[u64]| {
            if invert { page::<true>(out, prefix, x, y) } else { page::<false>(out, prefix, x, y) }
        };
        // A sleeping parallel pool can take longer to wake than a single
        // core needs to process several MiB, particularly between keystrokes.
        if a.len() >= 32 * PAGE {
            self.words
                .par_chunks_mut(PAGE)
                .zip(self.before.par_chunks_mut(PAGE / WORDS))
                .zip(a.par_chunks(PAGE))
                .zip(b.par_chunks(PAGE))
                .for_each(|(((out, p), x), y)| work(out, p, x, y));
        } else {
            work(&mut self.words, &mut self.before, a, b)
        }
        let mut sum = 0;
        for n in &mut self.before {
            let count = *n;
            *n = sum;
            sum += count;
        }
        self.count = sum;
    }
    pub fn words(&self) -> &[u64] {
        &self.words
    }
    pub fn len(&self) -> usize {
        self.count as usize
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn get(&self, rank: usize) -> Option<u32> {
        if rank >= self.len() {
            return None;
        }
        let i = self.before.partition_point(|&n| n <= rank as u32) - 1;
        let mut want = rank as u32 - self.before[i];
        let first = i * WORDS;
        for (j, &word) in self.words[first..].iter().take(WORDS).enumerate() {
            let n = word.count_ones();
            if want >= n {
                want -= n;
                continue;
            }
            let mut bits = word;
            for _ in 0..want {
                bits &= bits - 1
            }
            return Some(((first + j) * 64) as u32 + bits.trailing_zeros());
        }
        unreachable!("rank directory and data must agree")
    }
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &bits)| {
            let mut m = bits;
            std::iter::from_fn(move || {
                if m == 0 {
                    return None;
                }
                let id = (i * 64) as u32 + m.trailing_zeros();
                m &= m - 1;
                Some(id)
            })
        })
    }
}
