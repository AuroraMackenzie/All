use all_locale::tr;
use all_search::{
    catalog::Catalog,
    config::{self, Mode, Prefs, Sort},
    lists,
    search::{self, Request},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
mod hotkey;
mod service;
mod ui;
#[global_allocator]
static ALLOC: fsearch::alloc::Alloc = fsearch::alloc::Alloc;
fn usage() -> String {
    format!(
        r#"All · macOS arm64
  All                                  {}
  All --query 'ext:rs !test' [--json] [--metadata] [--limit N] [--export result.efu]
  All --mode fuzzy --query 'mian.rs'   FSearch
  All --mode content --query 'main'    {}
  All --query 'regex:"^report.*"' --case --path
  All --list saved.efu --query 'size:>2MB'
  All --status | --stdio | --mcp
  All --http PORT | --etp PORT  {}
  --auto  {}    --root DIR  {}
  --language en|es|zh-Hans|zh-Hant|it|fr|de|pt-BR|ja|ko
  --exclude DIR  --data DIR  --sort name|path|size|modified|created|ext|runs
  --desc  --word  --accents  --regex  --hide-hidden  --within DIR  --rebuild
  --wait-content {}
  --metadata {}"#,
        tr!(HelpGui),
        tr!(HelpContent),
        tr!(HelpNetwork),
        tr!(HelpScope),
        tr!(HelpRoots),
        tr!(HelpContentWait),
        tr!(HelpMetadata)
    )
}
fn main() {
    fsearch::no_materialize();
    if let Err(e) = run() {
        eprintln!("All · {e}");
        if std::env::args_os().skip(1).all(|arg| arg.to_string_lossy().starts_with("-psn_")) {
            ui::startup_error(&e)
        }
        std::process::exit(1)
    }
}
fn run() -> Result<(), String> {
    let base = config::base();
    let mut data = config::data_dir();
    let mut language = None;
    let mut args = std::env::args().skip(1).peekable();
    let mut automatic = false;
    let mut roots = Vec::new();
    let mut exclude = Vec::new();
    let mut port = 0u16;
    let mut cmd = "gui";
    let mut req = Request::default();
    let mut json_out = false;
    let mut metadata = false;
    let mut export = None;
    let mut ui_test = None;
    let mut wait = false;
    let mut rebuild = false;
    let mut list = None;
    let mut custom = false;
    while let Some(a) = args.next() {
        let mut next = || args.next().ok_or_else(|| tr!(MissingArgument, a));
        match a.as_str() {
            "--help" | "-h" => {
                println!("{}", usage());
                return Ok(());
            }
            "--version" => {
                println!("All {} · Apple Silicon", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--language" | "--lang" => {
                let code = next()?;
                let selected = all_locale::Language::parse(&code).ok_or_else(|| tr!(InvalidLanguage, code))?;
                selected.activate();
                language = Some(selected)
            }
            "--auto" => {
                automatic = true;
                custom = true
            }
            "--root" => {
                roots.push(PathBuf::from(next()?));
                custom = true
            }
            "--exclude" => exclude.push(PathBuf::from(next()?)),
            "--data" => {
                data = PathBuf::from(next()?);
                custom = true
            }
            "--within" => req.opt.within = Some(PathBuf::from(next()?)),
            "--mode" => {
                req.opt.mode = match next()?.as_str() {
                    "fuzzy" | "fsearch" => Mode::Fuzzy,
                    "content" => Mode::Content,
                    "exact" | "name" => Mode::Exact,
                    _ => return Err(tr!(InvalidMode).into()),
                }
            }
            "--query" | "-q" | "-search" => {
                cmd = "query";
                req.query = next()?
            }
            "--open-query" => req.query = next()?,
            "--list" => list = Some(PathBuf::from(next()?)),
            "--case" | "-case" => req.opt.case = true,
            "--path" | "-path" => req.opt.path = true,
            "--regex" | "-regex" => req.opt.regex = true,
            "--hide-hidden" => req.opt.hide_hidden = true,
            "--word" => req.opt.word = true,
            "--accents" => req.opt.accents = true,
            "--desc" => req.opt.reverse = true,
            "--json" => json_out = true,
            "--metadata" => metadata = true,
            "--rebuild" => rebuild = true,
            "--wait-content" => wait = true,
            "--sort" => {
                req.opt.sort = match next()?.as_str() {
                    "name" => Sort::Name,
                    "path" => Sort::Path,
                    "size" => Sort::Size,
                    "modified" => Sort::Modified,
                    "created" => Sort::Created,
                    "ext" => Sort::Extension,
                    "runs" => Sort::Runs,
                    _ => return Err(tr!(InvalidSort).into()),
                }
            }
            "--limit" => req.max = next()?.parse().map_err(|_| tr!(InvalidLimit))?,
            "--export" => export = Some(PathBuf::from(next()?)),
            "--ui-test" => ui_test = Some(PathBuf::from(next()?)),
            "--http" | "--etp" => {
                cmd = if a == "--http" { "http" } else { "etp" };
                port = next()?.parse().map_err(|_| tr!(InvalidPort))?;
            }
            "--stdio" | "stdio" => cmd = "stdio",
            "--mcp" | "mcp" => cmd = "mcp",
            "--status" => cmd = "status",
            a if a.starts_with("-psn_") => {}
            "-NSDocumentRevisionsDebugMode" | "-ApplePersistenceIgnoreState" => {
                args.next();
            }
            _ => return Err(tr!(UnknownArgument, a, usage())),
        }
    }
    config::mkdir(&data)?;
    let data = data.canonicalize().map_err(|e| e.to_string())?;
    let mut prefs = Prefs::load(&data)?;
    if let Some(lang) = language {
        prefs.language = lang
    }
    prefs.language.activate();
    if automatic && !roots.is_empty() {
        return Err(tr!(RootConflict).into());
    }
    if automatic {
        prefs.roots.clear();
        prefs.options.within = None
    }
    if !roots.is_empty() {
        prefs.roots = config::roots(&roots)?;
        prefs.options.within = None
    }
    prefs.exclude.extend(exclude.into_iter().map(|p| p.canonicalize().unwrap_or(p)));
    config::prepare(&base, &data, &mut prefs)?;
    if rebuild {
        prefs.generation = prefs.generation.wrapping_add(1);
        if !custom {
            prefs.save(&data)?
        }
    }
    if let Some(p) = list {
        req.offline = Some(Arc::new(Catalog::rows(lists::load(&p)?)))
    }
    if cmd == "query"
        && let Some(c) = req.offline.clone()
    {
        req.filters = prefs.filters;
        req.runs = Arc::new(prefs.runs);
        let plan = all_search::query::Plan::parse(&req.query, &req.opt, &req.filters)?;
        let res = search::exact(c, &plan, &req, true)?;
        return print_result(res, json_out, export, metadata);
    }
    let cx = all_search::start(&data, &prefs)?;
    if cmd == "gui" {
        return ui::run(cx, prefs, data, req, ui_test);
    }
    if cmd == "mcp" {
        all_search::server::mcp(cx, &data);
        return Ok(());
    }
    let start = Instant::now();
    while !cx.engine.status().ready
        || !fsearch::volumes::busy().is_empty()
        || wait && !cx.engine.content_ready()
        || (cx.engine.replaying() && start.elapsed() < Duration::from_secs(3))
    {
        if start.elapsed() > Duration::from_secs(600) {
            return Err(tr!(IndexTimeout).into());
        }
        std::thread::sleep(Duration::from_millis(15))
    }
    if matches!(cmd, "http" | "etp") {
        return service::serve(cx, prefs, port, cmd == "etp");
    }
    if cmd == "status" {
        println!("{}", cx.request(&json!({"op":"status"}))?);
        return Ok(());
    }
    if cmd == "stdio" {
        let mut out = std::io::stdout().lock();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let v: Value = serde_json::from_str(&line).unwrap_or_default();
            let value = if !v.is_object() { Err(tr!(JsonObject).into()) } else { cx.request(&v) };
            let v = value.unwrap_or_else(|e| json!({"ok":false,"id":v["id"],"error":e}));
            if writeln!(out, "{v}").is_err() || out.flush().is_err() {
                break;
            }
        }
        return Ok(());
    }
    req.runs = Arc::new(prefs.runs);
    req.filters = prefs.filters;
    print_result(search::execute(&cx, &req)?, json_out, export, metadata)
}
fn print_result(res: search::Results, json_out: bool, export: Option<PathBuf>, metadata: bool) -> Result<(), String> {
    if let Some(path) = export {
        let count = lists::export_results(&path, res.rows(), |_| true)?;
        eprintln!("{}", tr!(ExportCount, path.display(), count));
    }
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    if json_out {
        write!(
            out,
            "{{\"ok\":true,\"took_us\":{},\"count\":{},\"more\":{},\"hits\":[",
            res.micros,
            res.len(),
            res.more
        )
        .map_err(|e| e.to_string())?;
        for (i, mut row) in res.rows().enumerate() {
            if metadata {
                row.optional_fields()
            }
            if i > 0 {
                out.write_all(b",").map_err(|e| e.to_string())?
            }
            serde_json::to_writer(&mut out, &row).map_err(|e| e.to_string())?;
        }
        writeln!(out, "]}}").map_err(|e| e.to_string())?;
    } else {
        for r in res.rows() {
            let ok = if r.line > 0 {
                writeln!(out, "{}:{}: {}", r.path, r.line, r.detail)
            } else {
                writeln!(out, "{}", r.path)
            };
            if ok.is_err() {
                break;
            }
        }
        eprintln!(
            "{}",
            tr!(
                QueryDuration,
                res.len(),
                format_args!("{:.3}", res.micros as f64 / 1000.),
                res.source,
                if res.more { tr!(PartialResults) } else { "" }
            )
        );
    }
    Ok(())
}
