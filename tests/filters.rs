use all_search::{
    config::{Mode, Options, Prefs},
    search::{self, Request},
};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
#[test]
fn built_in_categories_mean_the_same_in_all_modes() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("categories-{}", std::process::id()));
    let selected = base.join("scope");
    fs::create_dir_all(selected.join("Pick.app")).unwrap();
    fs::create_dir(selected.join("Pick.md")).unwrap();
    for extension in ["eps", "mka", "m2ts", "markdown", "cab", "dylib", "woff2", "wasm", "mdx", "rs", "txt", "log"] {
        fs::write(selected.join(format!("PickFile.{extension}")), "NeedleText").unwrap();
    }
    std::os::unix::fs::symlink("PickFile.txt", selected.join("PickLink")).unwrap();
    fs::write(selected.join("scope-result.txt"), "ScopeFixture").unwrap();
    let prefs = Prefs { roots: vec![selected], ..Default::default() };
    let cx = all_search::start(&base.join("db"), &prefs).unwrap();
    let t = Instant::now();
    while !cx.engine.content_ready() {
        assert!(t.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(20));
    }
    let run = |q: &str, mode: Mode, filter: &str| {
        let req = Request {
            query: q.into(),
            opt: Options { mode, filter: filter.into(), ..Default::default() },
            ..Default::default()
        };
        let res = search::execute(&cx, &req).unwrap();
        let mut names = res.rows().map(|r| r.name().to_owned()).collect::<Vec<_>>();
        names.sort();
        names
    };
    let mut mismatches = vec![];
    for (category, _, _) in all_search::query::TYPES {
        let exact = run("Pick", Mode::Exact, category);
        let fuzzy = run("Pick", Mode::Fuzzy, category);
        if exact != fuzzy {
            mismatches.push(format!("{category}: {exact:?} vs {fuzzy:?}"));
        }
    }
    let docs = run("NeedleText", Mode::Content, "doc");
    let narrowed = run("Pick ext:rs", Mode::Fuzzy, "doc");
    let only_md = run("Pick ext:markdown", Mode::Fuzzy, "doc");
    let limited = cx.request(&serde_json::json!({"op":"search","q":"scope","limit":1})).unwrap();
    let whole = cx.request(&serde_json::json!({"op":"search","q":"in:/ scope","limit":1}));
    assert!(cx.engine.shutdown(Duration::from_secs(5)));
    fs::remove_dir_all(base).unwrap();
    assert!(mismatches.is_empty(), "{mismatches:#?}");
    assert!(docs.contains(&"PickFile.markdown".to_owned()), "{docs:?}");
    assert!(narrowed.is_empty(), "{narrowed:?}");
    assert_eq!(only_md, ["PickFile.markdown"]);
    for page in [Ok(limited), whole] {
        let result = page.unwrap();
        let hits = result["hits"].as_array().unwrap();
        assert_eq!(hits.len(), 1, "{result}");
        assert!(hits[0]["path"].as_str().unwrap().ends_with("/scope-result.txt"), "{result}");
    }
}
