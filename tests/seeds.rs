//! Differential tests for the bounded search accelerator. The file tree is
//! synthetic so an unprivileged checkout can exercise the same code paths.
use all_search::{
    catalog::Catalog,
    query::Plan,
    search::{self, Request},
};
use fsearch::{
    index::Index,
    live::Live,
    walk::{Listing, NONE, RawEnt},
};
use std::sync::Arc;
fn catalog(suffix: &str) -> Arc<Catalog> {
    let mut files = Listing::default();
    for i in 0..70_620u32 {
        let name = match i {
            57 => format!("Cafe\u{301} au lait 2026 {suffix}.PDF"),
            369 => format!("Straße-überprüfung-{suffix}.md"),
            70_500 => format!("前缀👨‍👩‍👧‍👦-報告書-{suffix}.zip"),
            _ if i % 381 == 0 => format!("XYZXYZXYZXYZXYZ-{i}.csv"),
            _ => format!("file-{:08x}-{i:07}.{suffix}", i.wrapping_mul(2654435761)),
        };
        files.ents.push(RawEnt {
            identity: Default::default(),
            name_off: files.names.len() as u32,
            name_len: name.len() as u16,
            kind: 0,
            size: 17,
            mtime: 10,
            child: NONE,
        });
        files.names.extend_from_slice(name.as_bytes());
    }
    let base = Index::build(vec![files], 0, 0, b"/fixture");
    Arc::new(Catalog::live(&Live::new(base)))
}
fn compare(c: &Arc<Catalog>, q: &str) {
    let r = Request { query: q.to_owned(), ..Default::default() };
    let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
    let basic = search::exact(c.clone(), &p, &r, false).unwrap();
    for _ in 0..2 {
        let optimized = search::exact(c.clone(), &p, &r, true).unwrap();
        assert!(basic.ids == optimized.ids, "{q} returned {} vs {}", optimized.len(), basic.len());
    }
}
#[test]
fn indexed_literal_is_exact_past_the_first_page_and_invalidates_with_the_base() {
    let a = catalog("alpha");
    let b = catalog("beta");
    for c in [&a, &b, &a] {
        let size = search::prepare(c.base.as_ref().unwrap());
        assert!(size > 0 && size < 5 * 1024 * 1024);
        for q in [
            "strasse-uber",
            "XYZXYZXY",
            "XYzXyzXyZxYz",
            "xyzxyzx",
            "報告書-",
            "👨‍👩‍👧‍👦-報告",
            "0005729.",
            "0065529.alpha",
            "11111.alpha",
            "0000168.beta",
            "\"Cafe au Lait\"",
            "-0000900",
            "-0000900.alpha",
            "xyzxyzx12345678",
            "file-deadbee",
            "-0029777.",
            "🙃missing",
            "folder:",
            "!folder: size:17",
        ] {
            compare(c, q);
        }
    }
}
