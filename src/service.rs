//! Query-only local compatibility endpoints. They are disabled by default.
//! All API results come from the same scoped catalog as the desktop window.
//! There is no path-serving route, file transfer or remote listener.
use all_locale::tr;
use all_search::{
    catalog::Row,
    config::{Options, Prefs, Sort},
    query::Plan,
    search::{self, Request},
    server::Ctx,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
type Params = BTreeMap<String, String>;
const MAX_RESULTS: usize = 10_000;
const MAX_LINE: u64 = 16_384;
struct Page {
    total: usize,
    rows: Vec<Row>,
}
struct Local {
    cx: Arc<Ctx>,
    prefs: Prefs,
    token: String,
}
impl Local {
    fn page(&self, args: &Params) -> Result<Page, String> {
        let get = |key: &str| args.get(key).map_or("", String::as_str);
        let count = arg_number(args, "count", MAX_RESULTS)?.min(MAX_RESULTS);
        let offset = arg_number(args, "offset", 0)?;
        let query = get("search");
        if query.is_empty() && flag(args, "hide_empty_search_results") {
            return Ok(Page { total: 0, rows: vec![] });
        }
        let sort = get("sort").to_ascii_lowercase();
        let sort = sort.strip_suffix("_ascending").or_else(|| sort.strip_suffix("_descending")).unwrap_or(&sort);
        let opt = Options {
            prefix: flag(args, "prefix"),
            suffix: flag(args, "suffix"),
            case: flag(args, "case"),
            path: flag(args, "path"),
            word: flag(args, "wholeword") || flag(args, "whole_word"),
            accents: flag(args, "diacritics"),
            regex: flag(args, "regex"),
            no_space: flag(args, "ignore_whitespace"),
            no_punct: flag(args, "ignore_punctuation"),
            reverse: get("ascending") == "0" || get("sort").to_ascii_lowercase().ends_with("_descending"),
            sort: match sort {
                "name" | "" => Sort::Name,
                "path" => Sort::Path,
                "date_modified" => Sort::Modified,
                "date_created" => Sort::Created,
                "extension" => Sort::Extension,
                "size" => Sort::Size,
                "rank" => Sort::Rank,
                _ => return Err("unknown sort".into()),
            },
            ..Default::default()
        };
        let r = Request {
            query: query.into(),
            opt,
            filters: self.prefs.filters.clone(),
            runs: Arc::new(self.prefs.runs.clone()),
            ..Default::default()
        };
        let mut p = Plan::parse(query, &r.opt, &r.filters)?;
        if !get("filter_search").is_empty() {
            let secondary = Options {
                prefix: flag(args, "filter_prefix"),
                suffix: flag(args, "filter_suffix"),
                case: flag(args, "filter_case"),
                path: flag(args, "filter_path"),
                word: flag(args, "filter_whole_word"),
                accents: flag(args, "filter_diacritics"),
                regex: flag(args, "filter_regex"),
                no_space: flag(args, "filter_ignore_whitespace"),
                no_punct: flag(args, "filter_ignore_punctuation"),
                ..Default::default()
            };
            p = p.intersect(Plan::parse(get("filter_search"), &secondary, &r.filters)?);
        }
        let catalog = self.cx.snapshot()?;
        let result = search::exact(catalog, &p, &r, true)?;
        let rows = (offset..result.len().min(offset.saturating_add(count))).filter_map(|i| result.row(i)).collect();
        Ok(Page { total: result.len(), rows })
    }
}
fn arg_number(args: &Params, k: &str, default: usize) -> Result<usize, String> {
    args.get(k).map_or(Ok(default), |v| v.parse().map_err(|_| format!("bad {k}")))
}
fn flag(args: &Params, k: &str) -> bool {
    args.get(k).is_some_and(|s| !matches!(s.as_str(), "0" | "" | "false"))
}
fn filetime(t: i64) -> String {
    if t == 0 { "0".into() } else { format!("{}", (t as i128 + 11644473600) * 10000000) }
}
fn decode(s: &str) -> Option<String> {
    let mut b = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(c) = bytes.next() {
        b.push(match c {
            b'+' => b' ',
            b'%' => (((bytes.next()? as char).to_digit(16)? << 4) | (bytes.next()? as char).to_digit(16)?) as u8,
            v => v,
        })
    }
    String::from_utf8(b).ok()
}
fn parameters(query: &str) -> Option<Params> {
    let mut args = Params::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, "1"));
        let name = decode(k)?.to_ascii_lowercase();
        let name = match name.as_str() {
            "s" | "q" => "search",
            "o" => "offset",
            "c" => "count",
            "j" => "json",
            "i" => "case",
            "m" => "diacritics",
            "w" => "wholeword",
            "p" => "path",
            "r" => "regex",
            s => s,
        };
        args.insert(name.into(), decode(v)?);
    }
    Some(args)
}
fn line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut text = String::new();
    if reader.take(MAX_LINE).read_line(&mut text)? == 0 {
        return Ok(None);
    }
    if !text.ends_with('\n') {
        return Err(io::Error::other("line too long"));
    }
    text.pop();
    if text.ends_with('\r') {
        text.pop();
    }
    Ok(Some(text))
}
fn send_json(out: &mut TcpStream, status: &str, v: Value) -> io::Result<()> {
    let response = serde_json::to_vec(&v)?;
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.len()
    )?;
    out.write_all(&response)
}
fn http(mut stream: TcpStream, local: &Local) -> io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let Some(first) = line(&mut input)? else { return Ok(()) };
    let mut auth = false;
    let mut end = false;
    for _ in 0..64 {
        let Some(l) = line(&mut input)? else { return Ok(()) };
        if l.is_empty() {
            end = true;
            break;
        }
        if let Some((name, value)) = l.split_once(':')
            && name.eq_ignore_ascii_case("authorization")
        {
            auth = value.trim().strip_prefix("Bearer ") == Some(local.token.as_str());
        }
    }
    if !end || !auth {
        return send_json(&mut stream, "401 Unauthorized", json!({"error":"authorization required"}));
    }
    let mut parts = first.split_ascii_whitespace();
    if parts.next() != Some("GET") {
        return send_json(&mut stream, "405 Method Not Allowed", json!({"error":"GET only"}));
    }
    let target = parts.next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if !matches!(path, "/" | "/search") {
        return send_json(&mut stream, "404 Not Found", json!({"error":"query only"}));
    }
    let Some(args) = parameters(query) else {
        return send_json(&mut stream, "400 Bad Request", json!({"error":"invalid encoding"}));
    };
    let page = match local.page(&args) {
        Ok(p) => p,
        Err(e) => return send_json(&mut stream, "400 Bad Request", json!({"error":e})),
    };
    let results: Vec<Value> = page
        .rows
        .iter()
        .map(|r| {
            let mut hit = json!({"type":if r.folder(){"folder"}else{"file"},"name":r.name()});
            if flag(&args, "path_column") {
                hit["path"] = json!(r.dir())
            }
            if flag(&args, "size_column") {
                hit["size"] = json!(r.size.to_string());
                if r.partial {
                    hit["partial"] = json!(true)
                }
            }
            if flag(&args, "date_modified_column") {
                hit["date_modified"] = json!(filetime(r.modified))
            }
            if flag(&args, "attributes_column") {
                hit["attributes"] = json!(r.flags())
            }
            hit
        })
        .collect();
    send_json(&mut stream, "200 OK", json!({"totalResults":page.total,"results":results}))
}
struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}
pub fn serve(cx: Arc<Ctx>, prefs: Prefs, port: u16, use_etp: bool) -> Result<(), String> {
    let token = std::env::var("ALL_ACCESS_TOKEN").unwrap_or_default();
    if token.len() < 16 || !token.bytes().all(|c| c.is_ascii_graphic()) {
        return Err(tr!(AuthMissing).into());
    }
    let service = Arc::new(Local { cx, prefs, token });
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| e.to_string())?;
    println!("{}", json!({"listening":listener.local_addr().map_err(|e|e.to_string())?.to_string()}));
    io::stdout().flush().map_err(|e| e.to_string())?;
    let n = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let s = conn.map_err(|e| e.to_string())?;
        if n.try_update(Ordering::AcqRel, Ordering::Acquire, |v| (v < 4).then_some(v + 1)).is_err() {
            continue;
        }
        let permit = Permit(n.clone());
        let local = service.clone();
        std::thread::spawn(move || {
            let _permit = permit;
            fsearch::no_materialize();
            let timeout = Some(Duration::from_secs(15));
            if s.set_write_timeout(timeout).is_ok() && s.set_read_timeout(timeout).is_ok() {
                let _ = if use_etp { etp(s, &local) } else { http(s, &local) };
            }
        });
    }
    Ok(())
}
fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\0'], " ")
}
fn etp(mut stream: TcpStream, local: &Local) -> io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let (mut user, mut auth) = (false, false);
    let mut args = Params::new();
    let mut output = io::BufWriter::new(&mut stream);
    output.write_all(b"220 All ETP search ready.\r\n")?;
    output.flush()?;
    while let Some(command) = line(&mut input)? {
        let (verb, rest) = command.split_once(' ').unwrap_or((&command, ""));
        let action = verb.to_ascii_uppercase();
        match action.as_str() {
            "QUIT" => {
                output.write_all(b"221 Goodbye.\r\n")?;
                return output.flush();
            }
            "FEAT" => output.write_all(b"211-Features:\r\n UTF8\r\n EVERYTHING\r\n211 End.\r\n")?,
            "USER" => {
                user = rest.eq_ignore_ascii_case("all");
                auth = false;
                args.clear();
                output.write_all(b"331 Password required.\r\n")?
            }
            "PASS" => {
                auth = user && rest == local.token;
                if !auth {
                    output.write_all(b"530 Access denied.\r\n")?;
                    return output.flush();
                }
                output.write_all(b"230 Logged in.\r\n")?
            }
            _ if !auth => output.write_all(b"530 Login required.\r\n")?,
            "SYST" => output.write_all(b"215 UNIX Type: L8\r\n")?,
            "NOOP" | "TYPE" | "OPTS" => output.write_all(b"200 OK.\r\n")?,
            "PWD" => output.write_all(b"257 \"/\"\r\n")?,
            "SITE" | "EVERYTHING" => {
                let suffix = if action == "SITE" {
                    match rest.split_once(' ') {
                        Some((command, v)) if command.eq_ignore_ascii_case("EVERYTHING") => v,
                        _ => {
                            output.write_all(b"502 Unsupported site command.\r\n")?;
                            output.flush()?;
                            continue;
                        }
                    }
                } else {
                    rest
                };
                let (command, value) = suffix.split_once(' ').unwrap_or((suffix, ""));
                let key = command.to_ascii_lowercase();
                match key.as_str() {
                    "query" => match local.page(&args) {
                        Err(e) => write!(output, "501 {}\r\n", clean(&e))?,
                        Ok(page) => {
                            write!(output, "200-Query results\r\n RESULT_COUNT {}\r\n", page.total)?;
                            for mut r in page.rows {
                                if flag(&args, "date_created_column") || flag(&args, "date_recently_changed_column") {
                                    r.stat()
                                }
                                if flag(&args, "path_column") {
                                    write!(output, " PATH {}\r\n", clean(r.dir()))?
                                }
                                if flag(&args, "attributes_column") {
                                    write!(output, " ATTRIBUTES {}\r\n", r.flags())?
                                }
                                if flag(&args, "size_column") {
                                    write!(output, " SIZE {}\r\n", r.size)?
                                }
                                if flag(&args, "date_modified_column") {
                                    write!(output, " DATE_MODIFIED {}\r\n", filetime(r.modified))?
                                }
                                if flag(&args, "date_created_column") {
                                    write!(output, " DATE_CREATED {}\r\n", filetime(r.created))?
                                }
                                if flag(&args, "file_list_filename_column") {
                                    write!(output, " FILE_LIST_FILENAME {}\r\n", clean(&r.source))?
                                }
                                if flag(&args, "date_recently_changed_column") {
                                    use std::os::unix::fs::MetadataExt;
                                    let ctime = std::fs::symlink_metadata(&r.path).map_or(0, |m| m.ctime());
                                    write!(output, " DATE_RECENTLY_CHANGED {}\r\n", filetime(ctime))?
                                }
                                write!(
                                    output,
                                    " {} {}\r\n",
                                    if r.folder() { "FOLDER" } else { "FILE" },
                                    clean(r.name())
                                )?
                            }
                            output.write_all(b"200 End.\r\n")?
                        }
                    },
                    "search"
                    | "filter_search"
                    | "sort"
                    | "offset"
                    | "count"
                    | "case"
                    | "path"
                    | "regex"
                    | "whole_word"
                    | "diacritics"
                    | "hide_empty_search_results"
                    | "prefix"
                    | "suffix"
                    | "ignore_punctuation"
                    | "ignore_whitespace"
                    | "filter_case"
                    | "filter_path"
                    | "filter_regex"
                    | "filter_whole_word"
                    | "filter_diacritics"
                    | "filter_ignore_punctuation"
                    | "filter_ignore_whitespace"
                    | "filter_prefix"
                    | "filter_suffix"
                    | "attributes_column"
                    | "path_column"
                    | "size_column"
                    | "date_modified_column"
                    | "date_created_column"
                    | "file_list_filename_column"
                    | "date_recently_changed_column" => {
                        args.insert(key, value.into());
                        output.write_all(b"200 OK.\r\n")?
                    }
                    _ => output.write_all(b"502 Unsupported query option.\r\n")?,
                }
            }
            _ => output.write_all(b"502 Only search commands are available.\r\n")?,
        }
        output.flush()?
    }
    Ok(())
}
