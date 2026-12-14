use all_search::{
    catalog::{Catalog, Row},
    config::Options,
    query::Plan,
    search::{self, Request},
};
use std::{collections::BTreeMap, sync::Arc};
fn names(q: &str, items: &[&str]) -> Result<Vec<String>, String> {
    let rows = items
        .iter()
        .map(|s| Row { path: format!("/test/{s}"), source: "offline".into(), ..Default::default() })
        .collect();
    let req = Request { query: q.into(), offline: Some(Arc::new(Catalog::rows(rows))), ..Default::default() };
    let p = Plan::parse(q, &req.opt, &req.filters)?;
    let mut out = search::exact(req.offline.clone().unwrap(), &p, &req, true)?
        .rows()
        .map(|r| r.name().to_owned())
        .collect::<Vec<_>>();
    out.sort();
    Ok(out)
}
#[test]
fn quoted_prefix_is_literal_but_field_can_take_quoted_value() {
    let files =
        ["ext:pdf", "paper.pdf", "file:report", "report", "size:2mb", "费用|预算.txt", "!修改<1>", "quote\"here"];
    for (q, file) in [
        (r#""ext:pdf""#, "ext:pdf"),
        (r#"ext:"pdf""#, "paper.pdf"),
        (r#""file:report""#, "file:report"),
        (r#""size:2mb""#, "size:2mb"),
        (r#""费用|预算""#, "费用|预算.txt"),
        (r#""!修改<1>""#, "!修改<1>"),
        (r#""quote""here""#, "quote\"here"),
        (r#"regex:"^file:rep.rt$""#, "file:report"),
    ] {
        assert_eq!(names(q, &files).unwrap(), [file], "{q}")
    }
    assert!(Plan::parse("\"open", &Options::default(), &BTreeMap::new()).is_err())
}
#[test]
fn scoped_modifiers_end_at_the_closing_bracket() {
    let files = [
        "AlphaZ.rs",
        "alphaZ.rs",
        "Betaz.rs",
        "betaz.rs",
        "AlphaZ.txt",
        "alpha.rs",
        "foo bar",
        "foo  bar",
        "file:report",
    ];
    assert_eq!(names("case:<Alpha|Beta> z ext:rs", &files).unwrap(), ["AlphaZ.rs", "Betaz.rs"]);
    assert_eq!(names("file:case:<Alpha|Beta> !ext:txt", &files).unwrap(), ["AlphaZ.rs", "Betaz.rs"]);
    assert_eq!(names("case:<Alpha|no-case:beta> ext:rs", &files).unwrap(), ["AlphaZ.rs", "Betaz.rs", "betaz.rs"]);
    assert_eq!(names(r#"regex*:^foo bar$"#, &files).unwrap(), ["foo bar"]);
    assert_eq!(names("regex*:file:report", &files).unwrap(), ["file:report"]);
    assert_eq!(names("!<Alpha Beta> <txt|report>", &files).unwrap(), ["AlphaZ.txt", "file:report"]);
    assert_eq!(names("case:<1|2>", &["11", "22", "xx"]).unwrap(), ["11", "22"]);
    assert!(names("case:<<foo>", &files).is_err());
}

#[test]
fn mac_locations_and_unicode_extension_matching_are_component_scoped() {
    let home = std::env::var("HOME").unwrap();
    let rows = [
        "Downloads/指标.报告",
        "Downloads/Work/Research.PDF",
        "Downloads-copy/Research.pdf",
        "Desktop/notes.TXT",
        "Downloads/Cafe\u{301}.MD",
        "Downloads/.env",
        "Downloads/名字.È",
        "Downloads/名字.É",
    ]
    .map(|p| Row { path: format!("{home}/{p}"), source: "offline".into(), ..Default::default() });
    let c = Arc::new(Catalog::rows(Vec::from(rows)));
    let count = |s: &str| {
        let r = Request { query: s.to_string(), ..Default::default() };
        let p = Plan::parse(s, &r.opt, &r.filters).unwrap();
        search::exact(c.clone(), &p, &r, true).unwrap().len()
    };
    assert_eq!(count("shell:downloads extension:pdf"), 1);
    assert_eq!(count("shell:downloads ext:报告"), 1);
    assert_eq!(count("shell:desktop extension:txt"), 1);
    assert_eq!(count("shell:downloads ext:"), 1);
    assert_eq!(count("shell:downloads ext:é"), 2);
    assert_eq!(count("diacritics:ext:é"), 1);
    assert_eq!(count("case:ext:é"), 0);
    assert_eq!(count("cafe"), 1);
    assert_eq!(count("diacritics:cafe"), 0);
    assert_eq!(count("diacritics:café"), 1);
    assert!(Plan::parse("shell:not-a-mac-place", &Options::default(), &BTreeMap::new()).is_err());
}
#[test]
fn local_seconds_minutes_and_offset_timestamps() {
    use all_search::dates::{date, parse_time};
    let t = parse_time("2025-03-18 14:23:37").unwrap();
    assert_eq!(date("2025-03-18 14:23:37", t), Some((t, t)));
    assert_eq!(date("2025-03-18 14:23", t), Some((t - 37, t + 22)));
    assert_eq!(date("2025-03-18T14:23:37", t), Some((t, t)));
    let iso = "2025-03-18T14:23:37+08:00";
    let offset = parse_time(iso).unwrap();
    assert_eq!(date(iso, t), Some((offset, offset)));
    assert!(date("2025-02-29", t).is_none())
}
#[test]
fn within_is_a_directory_boundary_and_never_matches_the_parent() {
    let c = Arc::new(Catalog::rows(
        ["/root/dir", "/root/dir/a", "/root/dir/sub/b", "/root/dir2/a"]
            .iter()
            .map(|p| Row { path: p.to_string(), source: "offline".into(), ..Default::default() })
            .collect(),
    ));
    let r = Request { opt: Options { within: Some("/root/dir".into()), ..Default::default() }, ..Default::default() };
    let p = Plan::parse("", &r.opt, &r.filters).unwrap();
    let actual: Vec<_> = search::exact(c, &p, &r, true).unwrap().rows().map(|r| r.path).collect();
    assert_eq!(actual, ["/root/dir/a", "/root/dir/sub/b"])
}

#[test]
fn incomplete_folders_never_report_false_empty_or_exact_matches() {
    let c = Arc::new(Catalog::rows(
        [
            ("known", 0, false, 1u8),
            ("no-access", 0, true, 1),
            ("partial", 2050, true, 1),
            ("plain", 0, false, 0),
            ("unknown-file", 0, true, 0),
        ]
        .into_iter()
        .map(|(path, size, partial, kind)| Row {
            path: format!("/root/{path}"),
            source: "list".into(),
            kind,
            size,
            partial,
            ..Default::default()
        })
        .collect(),
    ));
    let search = |q: &str| {
        let r = Request { query: q.into(), ..Default::default() };
        let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
        let mut names =
            search::exact(c.clone(), &p, &r, true).unwrap().rows().map(|r| r.name().to_owned()).collect::<Vec<_>>();
        names.sort();
        names
    };
    assert_eq!(search("empty:"), ["known"]);
    assert_eq!(search("size:0"), ["known", "plain"]);
    assert_eq!(search("size:<1kb"), ["known", "plain"]);
    assert_eq!(search("size:>1kb"), ["partial"]);
    assert!(search("size:2050").is_empty());
    assert_eq!(search("childcount:0"), ["known"]);
    assert_eq!(search("partial:"), ["no-access", "partial", "unknown-file"]);
    assert_eq!(search("folder: !partial:"), ["known"]);
}

#[test]
fn paired_kind_modifiers_can_remove_an_earlier_restriction() {
    assert_eq!(names("folder:nofolderonly:hello", &["hello"]).unwrap(), ["hello"]);
    assert_eq!(names("file:folder:nofolderonly:hello", &["hello"]).unwrap(), ["hello"]);
    assert!(names("file:nofileonly:folder:hello", &["hello"]).unwrap().is_empty());
}
