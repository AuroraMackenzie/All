//! Evaluate compound metadata and literal predicates in compact bit sets.
//! One million entries use 125 kB per intermediate set. Names and paths
//! remain compressed. Overlay rows go through the ordinary matcher.
use super::*;
use crate::query::Indexed;
use std::sync::{Mutex, Weak};

pub(super) struct Columns {
    kinds: [Vec<u64>; 3],
    slots: Vec<Vec<u32>>,
    folded_suffixes: HashMap<String, Vec<u32>>,
    // Wildcards also match directory names and extension-only dotfiles.
    other_suffixes: HashMap<String, Vec<u32>>,
}
type SharedColumns = (Weak<Index>, Arc<Columns>);
static COLUMNS: Mutex<Option<SharedColumns>> = Mutex::new(None);
pub(super) fn columns(b: &Arc<Index>) -> Option<Arc<Columns>> {
    if b.n > 10_000_000 {
        return None;
    }
    let mut cache = COLUMNS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((w, x)) = &*cache
        && w.ptr_eq(&Arc::downgrade(b))
    {
        return Some(x.clone());
    }
    b.prepare_directory_ranks();
    let mut x = Columns {
        kinds: std::array::from_fn(|_| vec![0u64; b.n.div_ceil(64)]),
        slots: vec![Vec::new(); 256],
        folded_suffixes: HashMap::new(),
        other_suffixes: HashMap::new(),
    };
    let (exts, info, names) = (b.name_ext(), b.name_info(), b.ent_names());
    let suffixes = b.ext_table();
    for i in 0..b.n {
        let kind = b.kind(i) & 3;
        let bit = 1 << (i % 64);
        if kind == 1 {
            x.kinds[1][i / 64] |= bit
        } else {
            x.kinds[0][i / 64] |= bit
        }
        if kind == 2 {
            x.kinds[2][i / 64] |= bit
        }
        let k = names.get(i) as usize;
        let slot = exts[k];
        if slot == 0 {
            continue;
        }
        // FSearch considers ".env" to have an extension, All treats the
        // leading dot as a hidden-file marker. Only ambiguous stems need
        // this extra check, including names longer than 255 UTF-8 bytes.
        if kind == 1 || info[k].stem == info[k].len {
            let raw = b.uname(k as u32);
            if kind == 1 || raw.first() == Some(&b'.') && !raw[1..].contains(&b'.') {
                if let Some((_, suffix)) = String::from_utf8_lossy(&raw).rsplit_once('.')
                    && !suffix.is_empty()
                {
                    x.other_suffixes.entry(fold(suffix, &Default::default())).or_default().push(i as u32);
                }
                continue;
            }
        }
        if slot == 255 || !suffixes[slot as usize].is_ascii() {
            let raw = b.uname(k as u32);
            let name = String::from_utf8_lossy(&raw);
            let suffix = ext(&name);
            if !suffix.is_ascii() {
                x.folded_suffixes.entry(fold(suffix, &Default::default())).or_default().push(i as u32);
            }
        }
        x.slots[slot as usize].push(i as u32);
    }
    let x = Arc::new(x);
    *cache = Some((Arc::downgrade(b), x.clone()));
    Some(x)
}
use crate::catalog::range_bits;
pub(super) fn directory_mask(b: &Index) -> Vec<u64> {
    from_fn(b, &Cancel::default(), |i| b.kind(i) & 3 == 1)
}
fn from_fn(b: &Index, cancel: &Cancel, yes: impl Fn(usize) -> bool + Sync) -> Vec<u64> {
    let mut words = vec![0u64; b.n.div_ceil(64)];
    words.par_chunks_mut(256).enumerate().for_each(|(block, words)| {
        for (j, w) in words.iter_mut().enumerate() {
            if cancel.stale() {
                break;
            }
            let a = (block * 256 + j) * 64;
            for i in a..(a + 64).min(b.n) {
                *w |= (yes(i) as u64) << (i % 64)
            }
        }
    });
    words
}
/// A selective left side, e.g. folder: size:>1gb, need only touch
/// the bits still set. Fall back to the dense, vectorizable path for
/// high occupancy. Out-of-range padding from a NOT is never dereferenced.
fn restrict(words: &mut [u64], n: usize, cancel: &Cancel, yes: impl Fn(usize) -> bool + Sync) -> bool {
    let sample = words.len().div_ceil(31);
    let hits = words.iter().step_by(31).map(|w| w.count_ones() as usize).sum::<usize>();
    if hits > sample * 32 {
        return false;
    }
    let handle = |(block, xs): (usize, &mut [u64])| {
        for (j, w) in xs.iter_mut().enumerate() {
            if *w == 0 {
                continue;
            }
            if cancel.stale() {
                return;
            }
            let base = (block * 512 + j) * 64;
            let mut keep = 0;
            let mut todo = *w;
            while todo != 0 {
                let bit = todo.trailing_zeros();
                todo &= todo - 1;
                let id = base + bit as usize;
                if id < n && yes(id) {
                    keep |= 1u64 << bit
                }
            }
            *w = keep;
        }
    };
    if words.len() > 8192 && hits * 31 > 18_000 {
        words.par_chunks_mut(512).enumerate().for_each(handle)
    } else {
        words.chunks_mut(512).enumerate().for_each(handle)
    }
    true
}
fn simple_suffix(t: &Text) -> Option<&str> {
    (usable(t) && t.f.suffix && !t.f.prefix && !t.f.whole)
        .then_some(t.literal.as_str())?
        .strip_prefix('.')
        .filter(|s| !s.is_empty() && !s.contains('.'))
}
fn bits(tree: &Indexed, b: &Arc<Index>, c: &Catalog, r: &Request) -> Option<Vec<u64>> {
    if r.cancel.stale() {
        return Some(vec![0; b.n.div_ceil(64)]);
    }
    let empty = || vec![0; b.n.div_ceil(64)];
    let words = match tree {
        Indexed::Kind(k) if b.n > 10_000_000 && *k < 2 => {
            // Include inaccessible and mount-point directory entries even
            // when no Listing was available. A child table alone omits them.
            let state = probe::current(b);
            if state.folder_mask.get().is_none() {
                let mask = from_fn(b, &r.cancel, |i| b.kind(i) & 3 == 1);
                if r.cancel.stale() {
                    return None;
                }
                let _ = state.folder_mask.set(mask);
            }
            let mut output = state.folder_mask.get()?.clone();
            if *k == 0 {
                for x in &mut output {
                    *x = !*x
                }
            }
            output
        }
        Indexed::Kind(k) => columns(b)?.kinds[*k as usize].clone(),
        Indexed::Every => vec![u64::MAX; b.n.div_ceil(64)],
        Indexed::Sources(roots) => {
            use std::os::unix::ffi::OsStrExt;
            let mut output = empty();
            for (path, yes) in roots.iter() {
                if let Some(id) = b.lookup(path.as_os_str().as_bytes()) {
                    crate::catalog::assign_bits(id as usize, id as usize + 1, &mut output, *yes);
                    if let Some(d) = b.dir_of(id) {
                        crate::catalog::assign_bits(
                            b.dir_start(d as usize) as usize,
                            b.dir_end(d as usize) as usize,
                            &mut output,
                            *yes,
                        )
                    }
                }
            }
            output
        }
        Indexed::Within(dir) => {
            use std::os::unix::ffi::OsStrExt;
            let mut output = empty();
            if let Some(d) = b.lookup(dir.as_os_str().as_bytes()).and_then(|id| b.dir_of(id)) {
                range_bits(b.dir_start(d as usize) as usize, b.dir_end(d as usize) as usize, &mut output)
            }
            output
        }
        Indexed::Extensions(values, folded) => {
            let rows = columns(b)?;
            let mut output = empty();
            let mut unknown = false;
            for v in values {
                if *folded && let Some(ids) = rows.folded_suffixes.get(v) {
                    for &id in ids {
                        output[id as usize / 64] |= 1 << (id % 64)
                    }
                }
                if *folded && !v.is_ascii() {
                    continue;
                }
                let slot = b.ext_slot(v.as_bytes());
                if slot == 255 {
                    unknown = true;
                    continue;
                }
                for &id in &rows.slots[slot as usize] {
                    output[id as usize / 64] |= 1 << (id % 64)
                }
            }
            if unknown {
                for &id in &rows.slots[255] {
                    if r.cancel.stale() {
                        break;
                    }
                    if c.with_name(id, |s| values.iter().any(|v| v.eq_ignore_ascii_case(ext(s)))) {
                        output[id as usize / 64] |= 1 << (id % 64)
                    }
                }
            }
            output
        }
        Indexed::Parent(t, slash) => {
            let mut output = empty();
            for k in 0..b.d {
                if r.cancel.stale() {
                    break;
                }
                if b.dir_len(k) == 0 {
                    continue;
                }
                let mut p = c.path(b.dir_entry(k));
                if *slash {
                    if !p.ends_with('/') {
                        p.push('/')
                    }
                } else {
                    p = p.replace('\\', "/")
                }
                if t.yes(&p) {
                    let a = b.dir_start(k) as usize;
                    range_bits(a, a + b.dir_len(k) as usize, &mut output);
                }
            }
            output
        }
        Indexed::Modified((a, z)) => from_fn(b, &r.cancel, |i| {
            let n = b.mtime(i) as i64;
            n != 0 && n >= *a && n <= *z
        }),
        Indexed::Size((a, z)) => from_fn(b, &r.cancel, |i| crate::query::matches_size(c.total(i as u32), (*a, *z))),
        Indexed::Name(t) => {
            if let Some(suffix) = simple_suffix(t) {
                let mut output = bits(&Indexed::Extensions(vec![suffix.to_owned()], true), b, c, r)?;
                if let Some(ids) = columns(b)?.other_suffixes.get(suffix) {
                    for &id in ids {
                        output[id as usize / 64] |= 1 << (id % 64)
                    }
                }
                return Some(output);
            }
            if !usable(t) {
                return None;
            }
            let cache = bank(b)?;
            let matches = bank_hits(&cache, t, &r.cancel, |id, batch| {
                batch.ids.extend(b.ents(id));
            });
            let mut output = empty();
            for xs in matches {
                for id in xs.ids {
                    output[id as usize / 64] |= 1 << (id % 64)
                }
            }
            output
        }
        Indexed::Not(a) => {
            let mut words = bits(a, b, c, r)?;
            for w in &mut words {
                *w = !*w
            }
            words
        }
        Indexed::And(children) | Indexed::Or(children) => {
            let (first, rest) = children.split_first()?;
            let mut words = bits(first, b, c, r)?;
            let all = matches!(tree, Indexed::And(_));
            for node in rest {
                if all && words.iter().all(|&w| w == 0) {
                    break;
                }
                if all {
                    let done = match node {
                        Indexed::Size((a, z)) => restrict(&mut words, b.n, &r.cancel, |i| {
                            crate::query::matches_size(c.total(i as u32), (*a, *z))
                        }),
                        Indexed::Modified((a, z)) => restrict(&mut words, b.n, &r.cancel, |i| {
                            let time = b.mtime(i) as i64;
                            time != 0 && time >= *a && time <= *z
                        }),
                        _ => false,
                    };
                    if done {
                        continue;
                    }
                }
                let rhs = bits(node, b, c, r)?;
                if all {
                    for (a, z) in words.iter_mut().zip(rhs) {
                        *a &= z
                    }
                } else {
                    for (a, z) in words.iter_mut().zip(rhs) {
                        *a |= z
                    }
                }
            }
            words
        }
    };
    Some(words)
}
/// Directory-only queries can reuse the visible IDs and totals for one
/// immutable catalog revision. Replacing a volume or a live edit creates a
/// different Catalog. Never publish the results of an interrupted build.
pub(super) fn folders(c: &Catalog, p: &Plan, r: &Request) -> Option<Vec<u32>> {
    let b = c.base.as_ref()?;
    let span = match p.expr.indexed.as_ref()? {
        Indexed::Kind(1) => None,
        Indexed::And(parts) => match parts.as_slice() {
            [Indexed::Kind(1), Indexed::Size(s)] | [Indexed::Size(s), Indexed::Kind(1)] => Some(*s),
            _ => return None,
        },
        _ => return None,
    };
    if b.n < 1024 || b.d > 2_000_000 {
        return None;
    }
    if c.folders.get().is_none() {
        let mask = bits(&Indexed::Kind(1), b, c, r)?;
        let mut ids = Vec::with_capacity(b.d);
        for (i, mut word) in mask.into_iter().enumerate() {
            if i % 512 == 0 && r.cancel.stale() {
                return Some(Vec::new());
            }
            word &= !c.dead[i];
            while word != 0 {
                let id = i as u32 * 64 + word.trailing_zeros();
                if c.valid(id) {
                    ids.push(id)
                }
                word &= word - 1;
            }
        }
        ids.extend(c.extra.iter().enumerate().filter(|(_, x)| x.folder()).map(|(i, _)| c.offset + i as u32));
        if ids.len() > 2_000_000 {
            return None;
        }
        if r.cancel.stale() {
            return Some(Vec::new());
        }
        let _ = c.folders.set(crate::catalog::Folders { ids, ..Default::default() });
    }
    let view = c.folders.get()?;
    let Some(s) = span else { return Some(view.ids.clone()) };
    if view.sizes.get().is_none() {
        let mut values = Vec::with_capacity(view.ids.len());
        for chunk in view.ids.chunks(1024) {
            if r.cancel.stale() {
                return Some(Vec::new());
            }
            values.extend(chunk.iter().map(|&id| c.total(id)));
        }
        if r.cancel.stale() {
            return Some(Vec::new());
        }
        let _ = view.sizes.set(values);
    }
    let sizes = view.sizes.get()?;
    let mut out = Vec::with_capacity(view.ids.len());
    for (&id, &size) in view.ids.iter().zip(sizes) {
        if crate::query::matches_size(size, s) {
            out.push(id)
        }
    }
    Some(out)
}
pub(super) fn evaluate(c: &Catalog, p: &Plan, r: &Request) -> Option<Vec<Batch>> {
    let b = c.base.as_ref()?;
    let tree = p.expr.indexed.as_ref()?;
    if matches!(tree,Indexed::Name(t) if simple_suffix(t).is_none()) || b.n < 1024 {
        return None;
    }
    let mut words = bits(tree, b, c, r)?;
    let mut live = vec![0; words.len()];
    for range in &c.spans {
        range_bits(range.start as usize, range.end as usize, &mut live)
    }
    let mut count = 0;
    for ((w, mask), dead) in words.iter_mut().zip(live).zip(&c.dead) {
        *w &= mask & !dead;
        count += w.count_ones() as usize
    }
    let mut ids = Vec::with_capacity(count);
    for (i, mut w) in words.into_iter().enumerate() {
        while w != 0 {
            ids.push((i * 64) as u32 + w.trailing_zeros());
            w &= w - 1
        }
    }
    let mut batches = vec![Batch { ids, ..Default::default() }];
    batches.extend(scan(c, p, r, c.offset as usize, c.len()));
    Some(batches)
}
#[cfg(test)]
mod tests {
    use super::range_bits;
    #[test]
    fn cross_word_intervals() {
        for a in 0..130 {
            for b in a..=192 {
                let mut x = [0; 3];
                range_bits(a, b, &mut x);
                let mut opposite = [!0; 3];
                crate::catalog::assign_bits(a, b, &mut opposite, false);
                assert_eq!(opposite, x.map(|w| !w));
                for i in 0..192 {
                    assert_eq!(x[i / 64] >> (i % 64) & 1 == 1, (a..b).contains(&i))
                }
            }
        }
    }
}
