//! Prepared, bounded bit columns for common file extensions. Sparse,
//! unusual or unprepared predicates fall back to the general evaluator.
use super::*;
use crate::{bitmap::Selection, query::Indexed};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct ResultIds {
    // For a compact base query, only new live IDs are kept here. For other
    // searches this is the full ordering (possibly sorted or fuzzy-ranked).
    pub(super) ordered: Vec<u32>,
    base: Option<Arc<Selection>>,
}
impl ResultIds {
    pub fn is_compact(&self) -> bool {
        self.base.is_some()
    }
    pub fn get(&self, i: usize) -> Option<u32> {
        if let Some(bits) = &self.base {
            if i < bits.len() { bits.get(i) } else { self.ordered.get(i - bits.len()).copied() }
        } else {
            self.ordered.get(i).copied()
        }
    }
    pub fn len(&self) -> usize {
        self.base.as_ref().map_or(0, |b| b.len()) + self.ordered.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.base.iter().flat_map(|b| b.iter()).chain(self.ordered.iter().copied())
    }
}
impl FromIterator<u32> for ResultIds {
    fn from_iter<I: IntoIterator<Item = u32>>(it: I) -> Self {
        Self { ordered: it.into_iter().collect(), base: None }
    }
}
impl PartialEq for ResultIds {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}
impl Eq for ResultIds {}

pub(super) struct Masks {
    files: Vec<u64>,
    extensions: HashMap<String, Vec<u64>>,
}
impl Masks {
    pub(super) fn build(b: &Index) -> Option<Self> {
        if b.n < 4096 || b.n > 150_000_000 {
            return None;
        }
        // The engine orders suffixes by number of distinct names. Cap both
        // the number of retained columns and their aggregate footprint.
        let n = b.n.div_ceil(64);
        let capacity = (64 * 1024 * 1024 / (n * 8)).saturating_sub(1).min(16);
        let mut names = Vec::<String>::new();
        let mut table = [0u8; 256];
        for (i, raw) in b.ext_table().iter().enumerate().take(255).skip(1) {
            let len = raw[0] as usize;
            if names.len() >= capacity || len == 0 {
                break;
            }
            let key = &raw[1..=len];
            if !key.is_ascii() {
                continue;
            }
            names.push(String::from_utf8_lossy(key).into_owned());
            table[i] = names.len() as u8;
        }
        if names.is_empty() {
            return None;
        }
        let (exts, info) = (b.name_ext(), b.name_info());
        let mut slot = Vec::with_capacity(b.u);
        for (i, &extid) in exts.iter().enumerate() {
            let j = extid as usize;
            let mut k = table[j];
            if j != 0 && (info[i].stem == info[i].len || j == 255 || !b.ext_table()[j].is_ascii()) {
                let raw = b.uname(i as u32);
                let s = String::from_utf8_lossy(&raw);
                let suffix = fold(ext(&s), &Default::default());
                k = names.iter().position(|s| *s == suffix).map_or(0, |p| p as u8 + 1)
            }
            slot.push(k)
        }
        let mut files = vec![0; n];
        let mut masks = vec![vec![0; n]; names.len()];
        let ids = b.ent_names();
        for i in 1..b.n {
            if b.kind(i) & 3 == 1 {
                continue;
            }
            let bit = 1u64 << (i % 64);
            files[i / 64] |= bit;
            let k = slot[ids.get(i) as usize];
            if k != 0 {
                masks[k as usize - 1][i / 64] |= bit
            }
        }
        Some(Self { files, extensions: names.into_iter().zip(masks).collect() })
    }
}
fn rule(tree: &Indexed) -> Option<(&str, bool)> {
    let (term, invert) = match tree {
        Indexed::And(nodes) => match nodes.as_slice() {
            [Indexed::Kind(0), expr] | [expr, Indexed::Kind(0)] => match expr {
                Indexed::Not(t) => (t.as_ref(), true),
                t => (t, false),
            },
            _ => return None,
        },
        other => (other, false),
    };
    if let Indexed::Extensions(values, true) = term
        && let [suffix] = values.as_slice()
    {
        Some((suffix, invert))
    } else {
        None
    }
}
pub(super) fn select(c: &Catalog, p: &Plan, r: &Request) -> Option<ResultIds> {
    if r.opt.sort != Sort::Rank
        || r.opt.reverse
        || p.limit.is_some()
        || r.max > 0
        || !p.dups.is_empty()
        || p.expr.seed.is_some()
    {
        return None;
    }
    let (ext, invert) = rule(p.expr.indexed.as_ref()?)?;
    let base = c.base.as_ref()?;
    let state = probe::current(base);
    let index = state.filters.get()?.as_ref()?;
    let suffix = index.extensions.get(ext)?;
    // Bind visibility to this immutable revision, never to the base alone.
    let visible = c.visible_files.get_or_init(|| {
        if matches!(&*c.spans,[s] if s.start==1 && s.end==c.offset) && c.dead.iter().all(|&w| w == 0) {
            return None;
        }
        let mut mask = vec![0; index.files.len()];
        for range in &c.spans {
            crate::catalog::range_bits(range.start as usize, range.end as usize, &mut mask)
        }
        for ((x, k), d) in mask.iter_mut().zip(&index.files).zip(&c.dead) {
            *x &= k & !d;
        }
        Some(mask)
    });
    let bits = Selection::filter(visible.as_deref().unwrap_or(&index.files), suffix, invert);
    let mut rows = ResultIds { base: Some(Arc::new(bits)), ..Default::default() };
    for part in scan(c, p, r, c.offset as usize, c.len()) {
        rows.ordered.extend(part.ids)
    }
    Some(rows)
}
