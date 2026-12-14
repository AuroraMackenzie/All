//! Check all ordered hits including scoped snapshots and live overlays.
use all_search::{
    bitmap::Selection,
    catalog::{Catalog, Row},
    query::Plan,
    search::{self, Request},
};
use fsearch::{
    index::Index,
    live::Live,
    walk::{Listing, NONE, RawEnt},
};
use std::sync::Arc;

#[test]
fn select_after_sparse_blocks_and_boundary_words() {
    let mut rows = vec![0u64; 66_651];
    let mut reject = vec![0u64; rows.len()];
    for i in 0..rows.len() {
        if i % 89 == 0 || i > 65_536 {
            rows[i] = 0x8f00_ffff_0000_a033u64.rotate_left(i as u32 % 64)
        }
        reject[i] = 0xcafe_a11a_5eed_74b8u64.rotate_left((i * 7) as u32 % 64);
    }
    for invert in [true, false] {
        let result = Selection::filter(&rows, &reject, invert);
        let reference: Vec<u32> = (0..rows.len() * 64)
            .filter(|&i| {
                let bit = 1u64 << (i % 64);
                rows[i / 64] & bit != 0 && ((reject[i / 64] & bit != 0) ^ invert)
            })
            .map(|x| x as u32)
            .collect();
        assert_eq!(result.len(), reference.len());
        assert!(result.iter().eq(reference.iter().copied()));
        for (i, id) in reference.iter().enumerate() {
            assert_eq!(result.get(i), Some(*id))
        }
        assert_eq!(result.get(reference.len()), None);
    }
    assert!(Selection::filter(&[], &[], false).is_empty());
}
#[test]
fn broad_results_are_ordered_and_live() {
    let mut list = Listing::default();
    for i in 0..8859 {
        let s = match i {
            0 => ".rs".to_string(),
            1 => "file.ŕs".into(),
            2 => "Folder.rs".into(),
            3 => "a..RS".into(),
            _ => format!("part{i}.{}", ["rs", "png", "pdf", "txt"][i % 4]),
        };
        list.ents.push(RawEnt {
            identity: Default::default(),
            name_off: list.names.len() as u32,
            name_len: s.len() as u16,
            kind: if i == 2 {
                1
            } else if i % 7 == 0 {
                2
            } else {
                0
            },
            size: i as u64,
            mtime: 1,
            child: if i == 2 { 1 } else { NONE },
        });
        list.names.extend_from_slice(s.as_bytes());
    }
    let live = Live::new(Index::build(vec![list, Listing { id: 1, ..Default::default() }], 0, 0, b"/"));
    search::prepare(&live.base);
    for revision in 0..3 {
        let mut view = Catalog::live(&live);
        if revision == 1 {
            view.extra.push(Row { path: "/late.rs".into(), ..Default::default() });
            view.extra.push(Row { path: "/late.jpeg".into(), ..Default::default() });
            view.extra.push(Row { path: "/folder.rs".into(), kind: 1, ..Default::default() });
            for i in (5..view.offset as usize).step_by(9) {
                view.dead[i / 64] |= 1 << (i % 64)
            }
        } else if revision == 2 {
            view.spans = vec![40..256, 661..8500]
        }
        let view = Arc::new(view);
        for (q, expected) in [
            ("file: !ext:rs", true),
            ("ext:rs", true),
            ("file: ext:png", true),
            ("!ext:rs file:", true),
            ("ext:png;pdf", false),
            ("!ext:rs", false),
            ("file: !ext:txt", true),
        ] {
            let r = Request { query: q.into(), ..Default::default() };
            let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
            let a = search::exact(view.clone(), &p, &r, true).unwrap();
            let b = search::exact(view.clone(), &p, &r, false).unwrap();
            assert_eq!(a.ids.is_compact(), expected, "{q}");
            assert_eq!(a.len(), b.len(), "{q}");
            assert!(a.ids == b.ids, "{q}");
            for i in (0..a.len()).step_by(113) {
                assert_eq!(a.row(i).unwrap().path, b.row(i).unwrap().path)
            }
        }
    }
}
