//! Deterministic archive fixture for the optional large-index test.
//!
//! The regular builder creates the dictionary, directory metadata and all
//! name structures. Repeated snapshots expand to disk, one column at a time,
//! so the test never needs a RawEnt for every file at once. The loader and
//! query execution are unmodified. Smaller catalogs must match Index::build
//! byte for byte, including the reverse map, every total and alignment byte.
use fsearch::{
    index::{Index, ZONE},
    walk::{Listing, NONE, RawEnt},
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufWriter, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

pub(super) const WIDTH: usize = 10_000;
const MTIME: u32 = 1_700_000_000;
pub(super) const BYTES: u64 = 4_096;

pub(super) fn file(slot: usize) -> String {
    // Numeric prefixes keep names in slot order. Extensions are distributed
    // across each snapshot, with txt among the two most frequent suffixes.
    let v = (slot as u32).wrapping_mul(0x85ebca6b);
    let suffix =
        ["txt", "pdf", "csv", "rs", "mp3", "md", "txt", "jpg", "tif", "zip", "pdf", "png", "toml", "mp4", "wav", "log"]
            [(v >> 28) as usize];
    format!("item-{slot:04}.{suffix}")
}
pub(super) fn directory(snapshot: usize) -> String {
    format!("snapshot-{snapshot:05}")
}

fn append(list: &mut Listing, name: &str, child: u32) {
    list.ents.push(RawEnt {
        identity: Default::default(),
        name_off: list.names.len() as u32,
        name_len: name.len() as u16,
        kind: u8::from(child != NONE),
        size: if child == NONE { BYTES } else { 0 },
        mtime: MTIME,
        child,
    });
    list.names.extend_from_slice(name.as_bytes());
}
fn reference(files: usize, full: bool) -> Index {
    let mut root = Listing::default();
    let mut groups = vec![];
    for i in 0..files.div_ceil(WIDTH) {
        let id = (i + 1) as u32;
        append(&mut root, &directory(i), id);
        let mut group = Listing { id, ..Default::default() };
        if full || i == 0 {
            for j in 0..WIDTH.min(files - i * WIDTH) {
                append(&mut group, &file(j), NONE)
            }
        }
        groups.push(group);
    }
    groups.push(root);
    Index::build(groups, 0, 0, b"/")
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work");
        fs::create_dir_all(&base).unwrap();
        let p = base.join(format!("archive-fixture-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bits_for(count: usize) -> usize {
    (usize::BITS - count.saturating_sub(1).leading_zeros()) as usize
}
fn pack(out: &mut impl Write, values: impl Iterator<Item = usize>, width: usize) {
    let (mut word, mut bits) = (0u128, 0usize);
    for n in values {
        debug_assert!((n as u128) < 1u128 << width);
        word |= (n as u128) << bits;
        bits += width;
        if bits >= 64 {
            out.write_all(&(word as u64).to_le_bytes()).unwrap();
            word >>= 64;
            bits -= 64
        }
    }
    out.write_all(&word.to_le_bytes()[..bits.div_ceil(8)]).unwrap();
    out.write_all(&[0; 8]).unwrap();
}

// The index encodes 64 integers at a time as a minimum plus bit-packed
// differences. In this fixture most file runs are uniform. The table is
// small even on the largest input.
fn runs(out: &mut impl Write, len: usize, get: impl Fn(usize) -> usize) -> usize {
    let mut tails = Vec::new();
    let header = len.div_ceil(64) + 1;
    for start in (0..len).step_by(64) {
        let range = start..len.min(start + 64);
        let (lo, hi) = range.clone().map(&get).fold((usize::MAX, 0usize), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let w = bits_for(hi - lo + 1);
        let at = header + tails.len() / 8;
        out.write_all(&(lo as u32).to_le_bytes()).unwrap();
        out.write_all(&(at as u32).to_le_bytes()).unwrap();
        if w != 0 {
            let end = tails.len() + 8 * w;
            pack(&mut tails, range.map(|i| get(i) - lo), w);
            tails.resize(end, 0);
        }
    }
    let words = tails.len() / 8;
    out.write_all(&[0; 4]).unwrap();
    out.write_all(&((header + words) as u32).to_le_bytes()).unwrap();
    out.write_all(&tails).unwrap();
    out.write_all(&[0; 8]).unwrap();
    words
}

fn stream(dir: &Scratch, files: usize) -> PathBuf {
    let d = files.div_ceil(WIDTH) + 1;
    let n = files + d;
    assert!(files >= WIDTH && n <= 150_000_000);
    let template = reference(files, false);
    let u = template.u;
    assert_eq!((template.d, u), (d, d + WIDTH));
    let small = dir.0.join("dictionary.idx");
    template.save(&small).unwrap();
    let raw = fs::read(small).unwrap();
    assert_eq!(&raw[..8], b"ALLIDX05");
    let mut start = 4096;
    let mut parts = HashMap::new();
    for (label, len) in template.sections() {
        parts.insert(label, &raw[start..start + len]);
        start = (start + len).next_multiple_of(64);
    }
    let path = dir.0.join("archive.idx");
    let mut out = BufWriter::with_capacity(1024 * 1024, File::create_new(&path).unwrap());
    let mut header = raw[..4096].to_vec();
    out.write_all(&header).unwrap();
    let mut words = [0; 7];
    let left = |i: usize| if i == 0 { 1 } else { d + (i - 1) * WIDTH };
    let right = |i: usize| if i == 0 { d } else { n.min(d + i * WIDTH) };
    let kind = |i: usize| usize::from(i < d);
    let size = |i: usize| usize::from(i >= d) * BYTES as usize;
    let time = |i: usize| if i == 0 { 0 } else { MTIME as usize };
    let mut parent = vec![0u64; n.div_ceil(64)];
    parent[0] = 1;
    for i in 0..d {
        let p = left(i);
        parent[p / 64] |= 1u64 << (p % 64)
    }
    for (label, _) in template.sections() {
        match label {
            "NameBits" | "NameBase" | "NameOff" | "Names" | "DirEntry" | "DirPrior" | "DirParent" | "NamePrior"
            | "NameInfo" | "NameExt" | "Exts" => {
                out.write_all(parts[label]).unwrap();
            }
            "EntName" => pack(&mut out, (0..d).chain((0..files).map(|i| d + i % WIDTH)), bits_for(u)),
            "Kind" => pack(&mut out, (0..n).map(kind), 4),
            "Parent" => {
                for x in &parent {
                    out.write_all(&x.to_le_bytes()).unwrap()
                }
            }
            "ParentRank" => {
                let mut before = 0u32;
                for x in &parent {
                    out.write_all(&before.to_le_bytes()).unwrap();
                    before += x.count_ones()
                }
                assert_eq!(before as usize, d + 1);
            }
            "ParentMap" => pack(&mut out, std::iter::once(0).chain(0..d), bits_for(d)),
            "Size" => words[0] = runs(&mut out, n, size),
            "Mtime" => words[1] = runs(&mut out, n, time),
            "DirStart" => words[3] = runs(&mut out, d, left),
            "DirLen" => words[4] = runs(&mut out, d, |i| right(i) - left(i)),
            "DirEnd" => words[5] = runs(&mut out, d, |i| if i == 0 { n } else { right(i) }),
            "NameEntsOff" => {
                let offsets =
                    (0..d).chain((0..=WIDTH).map(|slot| d + slot * (files / WIDTH) + slot.min(files % WIDTH)));
                pack(&mut out, offsets, bits_for(n + 1))
            }
            "NameEnts" => {
                let entries = (0..WIDTH).flat_map(|k| (k..files).step_by(WIDTH).map(move |x| d + x));
                pack(&mut out, (0..d).chain(entries), bits_for(n))
            }
            "Zones" => {
                for lo in (0..n).step_by(ZONE) {
                    let hi = n.min(lo + ZONE) - 1;
                    for value in [size(hi), time(lo), time(hi), (1 << kind(lo)) | (1 << kind(hi))] {
                        out.write_all(&(value as u32).to_le_bytes()).unwrap();
                    }
                }
            }
            _ => panic!("unexpected section {label}"),
        }
        let offset = out.stream_position().unwrap();
        out.seek(SeekFrom::Start(offset.next_multiple_of(64))).unwrap();
    }

    // All entries use the standard synthetic zero identity, no hard links,
    // no partial flags and no mounted volumes. The zero columns occupy
    // logical space without writing gigabytes of zeroes to the user's disk.
    out.write_all(&[0; 24]).unwrap();
    out.write_all(&(files as u64 * BYTES).to_le_bytes()).unwrap();
    for i in 1..d {
        out.write_all(&(((right(i) - left(i)) as u64) * BYTES).to_le_bytes()).unwrap();
    }
    out.seek(SeekFrom::Current((n * 16 + d * 4) as i64)).unwrap();
    out.write_all(b"[]").unwrap();
    for (field, v) in [(0, n), (6, d + 1), (8, words[0]), (9, words[1]), (11, words[3]), (12, words[4]), (13, words[5])]
    {
        header[8 + 8 * field..16 + 8 * field].copy_from_slice(&(v as u64).to_le_bytes());
    }
    out.rewind().unwrap();
    out.write_all(&header).unwrap();
    out.flush().unwrap();
    path
}

pub(super) fn cross_check(files: usize) {
    let dir = Scratch::new();
    let actual = stream(&dir, files);
    let expected = dir.0.join("standard.idx");
    reference(files, true).save(&expected).unwrap();
    let (a, b) = (fs::read(actual).unwrap(), fs::read(expected).unwrap());
    if let Some(at) = a.iter().zip(&b).position(|(a, b)| a != b) {
        panic!("{files} files differ at offset {at}: {} vs {}", a[at], b[at]);
    }
    assert_eq!(a.len(), b.len());
}

pub(super) fn build(files: usize) -> Index {
    let dir = Scratch::new();
    let path = stream(&dir, files);
    let index = Index::load(&path).unwrap();
    assert_eq!(index.n, files + files.div_ceil(WIDTH) + 1);
    assert_eq!(index.d, files.div_ceil(WIDTH) + 1);
    index
}
