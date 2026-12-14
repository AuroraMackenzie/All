use all_search::{
    catalog::{Catalog, Row},
    config::{Options, Sort},
    query::Plan,
    search::{self, Request},
};
use fsearch::{
    index::Index,
    live::Live,
    walk::{KIND_DIR, KIND_FILE, Listing, NONE, RawEnt},
};
use std::sync::Arc;
fn results(c: Arc<Catalog>, q: &str, sort: Sort, fast: bool) -> Vec<String> {
    let r = Request { query: q.into(), opt: Options { sort, ..Default::default() }, ..Default::default() };
    let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
    search::exact(c, &p, &r, fast).unwrap().rows().map(|r| r.path).collect()
}
#[test]
fn natural_filename_sort_is_numeric_even_for_long_integers() {
    let expected =
        ["卷0.txt", "卷1.txt", "卷2.txt", "卷02.txt", "卷10.txt", "卷100.txt", "卷1000000000000000000000.txt"];
    let rows = expected
        .iter()
        .rev()
        .map(|s| Row { path: s.to_string(), source: "test".into(), ..Default::default() })
        .collect();
    assert_eq!(results(Arc::new(Catalog::rows(rows)), "", Sort::Name, true), expected);
}
fn add(list: &mut Listing, name: &str, child: u32) {
    list.ents.push(RawEnt {
        identity: Default::default(),
        name_off: list.names.len() as u32,
        name_len: name.len() as u16,
        kind: if child != NONE { KIND_DIR } else { KIND_FILE },
        size: 37,
        mtime: 15,
        child,
    });
    list.names.extend_from_slice(name.as_bytes());
}
#[test]
fn optimized_suffix_and_name_ranking_match_exhaustive() {
    let mut l = Listing::default();
    for i in 0..2100 {
        add(&mut l, &format!("文件{i}.rs"), NONE)
    }
    for i in 0..500 {
        add(&mut l, &format!("k{i}.type{i}"), NONE)
    }
    for name in [
        ".rs",
        "A.Rs",
        ".scratch.rs",
        "a.rŚ",
        "afile.Ç",
        "other.Ç",
        "é.é",
        ".e",
        "e",
        "k.E",
        "exe.",
        "foo.tar.gz",
        "ß.rS",
        "abc..rs",
        "alpha.ǵz",
        "r.s",
        ".rs.rs",
        "A.TXT",
        "foo.rş",
    ] {
        add(&mut l, name, NONE)
    }
    add(&mut l, "directory.rs", 1);
    add(&mut l, "folder.rś", 2);
    let mut dir = Listing { id: 1, partial: true, ..Default::default() };
    add(&mut dir, "nested.rs", NONE);
    let live = Live::new(Index::build(vec![l, dir, Listing { id: 2, ..Default::default() }], 1, 1, b""));
    let c = Arc::new(Catalog::live(&live));
    for q in [
        "*.rs",
        "ext:rs",
        "*.rs|*.txt",
        "*.type499",
        "file: *.rs",
        "folder: *.rs",
        "*.tar.gz",
        "*.e",
        "*.Ç",
        "ext:Ç",
        "ext:é",
        "*.gz",
        "*.rS",
        "endswith:.rs",
        "!*.txt",
        "*.",
        "*.rs !ext:rs",
        "folder: size:37",
        "folder: size:<2000",
        "size:37",
        "folder: size:>1",
        "size:<999",
        "partial:",
        "doc:|*.type312",
        "*.rs size:>0",
    ] {
        for sort in [Sort::Rank, Sort::Name] {
            let got = results(c.clone(), q, sort, true);
            let expected = results(c.clone(), q, sort, false);
            assert!(
                got == expected,
                "{q} {:?}: {} vs {} first unequal {:?}",
                sort,
                got.len(),
                expected.len(),
                got.iter().zip(&expected).position(|(x, y)| x != y)
            );
        }
    }
}

// The compact index stores only directories which own a listing. Empty
// directories and unopened mounts may be missing from that table. Check
// all word boundaries, including the sentinel at n.
#[test]
fn prepared_directory_lookups_obey_original_ranges() {
    use fsearch::walk::FLAG_MOUNT;
    for n in [1, 62, 63, 64, 65, 127, 128, 129, 512, 1320, 4095] {
        let mut root = Listing::default();
        let mut children = vec![];
        for i in 0..n {
            let tag = format!("item-{i}");
            let child = if i % 5 == 0 {
                let j = 1 + children.len() as u32;
                children.push(Listing { id: j, ..Default::default() });
                j
            } else {
                NONE
            };
            let kind = if child != NONE {
                KIND_DIR
            } else if i % 11 == 0 {
                KIND_DIR | FLAG_MOUNT
            } else {
                KIND_FILE
            };
            root.ents.push(RawEnt {
                identity: Default::default(),
                name_off: root.names.len() as u32,
                name_len: tag.len() as u16,
                child,
                kind,
                size: 0,
                mtime: 0,
            });
            root.names.extend(tag.as_bytes());
        }
        children.push(root);
        let index = Index::build(children, 0, 0, b"/");
        let before: Vec<_> = (0..=index.n as u32).map(|e| (index.dir_of(e), index.dirs_before(e))).collect();
        index.prepare_directory_ranks();
        for (k, pair) in before.into_iter().enumerate() {
            let e = k as u32;
            assert_eq!((index.dir_of(e), index.dirs_before(e)), pair, "n={n} e={e}");
        }
        assert_eq!(index.dirs_before(u32::MAX), index.d);
        assert_eq!(index.dir_of(u32::MAX), None);
    }
}

#[test]
fn weak_short_fuzzy_queries_recover_common_transpositions_without_widening_exact_search() {
    use fsearch::{Query, query::Searcher};
    let mut l = Listing::default();
    for name in [
        "main.rs",
        "git.rs",
        "snap.rs",
        "live.rs",
        "lib.rs",
        "frecency.rs",
        "firstrun.rs",
        "file-128.log",
        "file-127.log",
    ] {
        add(&mut l, name, NONE);
    }
    let live = Live::new(Index::build(vec![l], 1, 1, b""));
    let test = |text: &str| {
        let q = Query::parse(text, "").unwrap();
        Searcher { live: &live }
            .search(&q)
            .iter()
            .map(|hit| {
                let mut p = vec![];
                live.base.path(hit.idx as usize, &mut p);
                String::from_utf8(p).unwrap()
            })
            .collect::<Vec<_>>()
    };
    for (miss, want) in [
        ("mian", "/main.rs"),
        ("nsap", "/snap.rs"),
        ("igt", "/git.rs"),
        ("ilve", "/live.rs"),
        ("lkib", "/lib.rs"),
        ("frecexy", "/frecency.rs"),
        ("irsturn", "/firstrun.rs"),
    ] {
        assert!(test(miss).iter().take(5).any(|v| v == want), "{miss}: {:?}", test(miss));
    }
    assert_eq!(test("git")[0], "/git.rs");
    assert_eq!(test("snap")[0], "/snap.rs");
    assert!(test("ext:pdf mian").is_empty());
    assert!(test("file-129").is_empty());
    assert!(test("zy").is_empty());
    assert!(test("ig").iter().all(|p| p.ends_with(".log")));
    assert!(test("'mian").is_empty());
    let c = Arc::new(Catalog::live(&live));
    assert!(results(c, "mian", Sort::Rank, true).is_empty());
}

#[test]
fn typing_and_backtracking_across_live_snapshots_preserve_exact_order() {
    let mut l = Listing::default();
    for i in 0..17501 {
        let title = [
            "résumé",
            "résumé-more",
            "fass",
            "summer",
            "Faß",
            "All",
            "ÁLL",
            "fall",
            "配件清单",
            "臺灣",
            "文件夹",
            "案卷",
            "读写",
            "WiFi",
            "Café",
        ][i % 15];
        add(&mut l, &format!("{title}{i}.txt"), NONE)
    }
    for n in ["resume", "all", "Café", "fass", "s", "ß", "txt", "案卷", "all docs", "all-文档"] {
        add(&mut l, n, NONE)
    }
    let live = Live::new(Index::build(vec![l], 1, 1, b"/"));
    for revision in 0..3 {
        let mut c = Catalog::live(&live);
        if revision == 1 {
            for i in (1..c.offset).step_by(5) {
                c.dead[i as usize / 64] |= 1 << (i % 64)
            }
            for p in ["/resume-first", "/resume", "/Café", "/my notes", "/all", "/aLL-new", "/案卷"] {
                c.extra.push(Row { path: p.into(), ..Default::default() })
            }
        } else if revision == 2 {
            c.spans = vec![10..800, 12000..14000]
        }
        let c = Arc::new(c);
        for q in [
            "a",
            "al",
            "all",
            "all-",
            "al",
            "ALl",
            "all",
            "café",
            "cafe1",
            "CAFÉ",
            "s",
            "ss",
            "fass",
            "ß",
            "案",
            "案卷",
            "res",
            "resu",
            "resume",
            "résumé",
            "resume1",
            "résumé1",
            "x1234",
            "x12345",
            "txt",
            "txt",
            "startwith:al",
            "exact:all",
            "*.txt",
            "case:ALL",
            "!all",
            "all file:",
            "\"all docs\"",
        ] {
            let r = Request { query: q.into(), ..Default::default() };
            let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
            let fast = search::exact(c.clone(), &p, &r, true).unwrap();
            let exhaustive = search::exact(c.clone(), &p, &r, false).unwrap();
            assert!(fast.ids == exhaustive.ids, "revision {revision}, {q}, {} vs {}", fast.len(), exhaustive.len())
        }
    }
}

#[test]
fn directory_filters_share_only_one_visible_revision() {
    let mut root = Listing::default();
    for i in 0..2056 {
        add(&mut root, &format!("file{i}.txt"), NONE)
    }
    add(&mut root, "Folder", 1);
    add(&mut root, "Second", 2);
    let mut child = Listing { id: 1, ..Default::default() };
    let second = Listing { id: 2, partial: true, ..Default::default() };
    add(&mut child, "report.pdf", NONE);
    let live = Live::new(Index::build(vec![root, child, second], 1, 1, b"/"));
    let mut initial = Catalog::live(&live);
    initial.extra.push(Row { kind: 1, path: "/Extra".into(), size: 91, ..Default::default() });
    let mut updated = Catalog::live(&live);
    let folder = live.base.lookup(b"/Folder").unwrap();
    updated.dead[folder as usize / 64] |= 1 << (folder % 64);
    let a = Arc::new(initial);
    let b = Arc::new(updated);
    assert_eq!(results(a.clone(), "folder:", Sort::Rank, true).len(), 3);
    assert_eq!(results(b.clone(), "folder:", Sort::Rank, true).len(), 1);
    for c in [a.clone(), b, a] {
        for q in [
            "folder:",
            "folder: size:0",
            "folder: size:37",
            "size:>0 folder:",
            "folder: size:>100",
            "folder: size:<50",
            "folder: size:>=0",
            "folder: size:1..100",
        ] {
            assert_eq!(results(c.clone(), q, Sort::Rank, true), results(c.clone(), q, Sort::Rank, false), "{q}");
        }
    }
}
