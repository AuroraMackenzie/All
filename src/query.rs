use crate::{
    catalog::{Item, ext, split},
    config::Options,
    dates::{self, Span},
    matcher::{Flags, Text, expand},
};
use all_locale::tr;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    path::Path,
    sync::Arc,
};

pub use fsearch::query::TYPES;
type Check = Arc<dyn Fn(&Item<'_>) -> bool + Sync + Send>;
/// Optional lossless evaluation using columns of the immutable name index.
/// The regular predicate remains authoritative for live overlays, offline
/// files, unsupported expressions and differential tests.
#[derive(Clone)]
pub(crate) enum Indexed {
    Kind(u8),
    Extensions(Vec<String>, bool),
    Within(std::path::PathBuf),
    Sources(Arc<[(std::path::PathBuf, bool)]>),
    Name(Text),
    Size(Span),
    Modified(Span),
    Parent(Text, bool),
    Every,
    And(Vec<Indexed>),
    Or(Vec<Indexed>),
    Not(Box<Indexed>),
}
#[derive(Clone)]
pub struct Expr {
    pub(crate) indexed: Option<Indexed>,
    pub cost: u8,
    pub seed: Option<Text>,
    pub simple: bool,
    pub check: Check,
}
fn pred(cost: u8, f: impl Fn(&Item<'_>) -> bool + Sync + Send + 'static) -> Expr {
    Expr { cost, check: Arc::new(f), seed: None, simple: false, indexed: None }
}
impl Expr {
    fn indexed(mut self, test: Indexed) -> Self {
        self.indexed = Some(test);
        self
    }
}
fn both(mut a: Vec<Expr>) -> Expr {
    if a.is_empty() {
        return pred(0, |_| true).indexed(Indexed::Every);
    }
    if a.len() == 1 {
        return a.pop().unwrap();
    }
    a.sort_by_key(|e| e.cost);
    let seed = a.iter().filter_map(|e| e.seed.as_ref()).max_by_key(|t| t.literal.len()).cloned();
    let indexed = a.iter_mut().map(|p| p.indexed.take()).collect::<Option<Vec<_>>>().map(Indexed::And);
    let mut e = pred(a.last().map_or(0, |e| e.cost), move |r| a.iter().all(|e| (e.check)(r)));
    e.seed = seed;
    e.indexed = indexed;
    e
}
fn either(mut a: Vec<Expr>) -> Expr {
    if a.len() == 1 {
        return a.pop().unwrap();
    }
    a.sort_by_key(|p| p.cost);
    let indexed = a.iter_mut().map(|p| p.indexed.take()).collect::<Option<Vec<_>>>().map(Indexed::Or);
    let mut e = pred(a.last().map_or(0, |p| p.cost), move |r| a.iter().any(|p| (p.check)(r)));
    e.indexed = indexed;
    e
}
fn neg(mut e: Expr) -> Expr {
    let indexed = e.indexed.take().map(|p| Indexed::Not(Box::new(p)));
    let mut n = pred(e.cost, move |r| !(e.check)(r));
    n.indexed = indexed;
    n
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dup {
    Name,
    Stem,
    Size,
    Modified,
    Created,
    Accessed,
    Flags,
    Hash,
}
#[derive(Clone)]
pub struct Plan {
    pub expr: Expr,
    pub dups: Vec<(Dup, bool)>,
    pub limit: Option<usize>,
    pub now: i64,
}
#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Not,
    Or,
    L,
    R,
}
fn tokenize(s: &str) -> Result<Vec<Token>, String> {
    // NUL cannot occur in a pathname. Use it only inside the lexer to
    // distinguish a quoted colon from an unquoted field delimiter.
    if s.contains('\0') {
        return Err(tr!(NullCharacter).into());
    }
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut it = s.chars().peekable();
    let mut q = false;
    let flush = |a: &mut Vec<Token>, b: &mut String| {
        if !b.is_empty() {
            a.push(Token::Word(std::mem::take(b)))
        }
    };
    while let Some(c) = it.next() {
        if c == '"' {
            if q && it.peek() == Some(&'"') {
                it.next();
                buf.push('"')
            } else {
                q = !q
            }
            continue;
        }
        if q {
            buf.push(if c == ':' { '\0' } else { c });
            continue;
        }
        if c == ':'
            && buf.ends_with('*')
            && buf.trim_end_matches('*').rsplit(':').next().is_some_and(|k| {
                matches!(
                    k.to_ascii_lowercase().as_str(),
                    "regex"
                        | "re"
                        | "case"
                        | "path"
                        | "nocase"
                        | "exact"
                        | "wfn"
                        | "nowildcards"
                        | "content"
                        | "contentregex"
                )
            })
        {
            buf.pop();
            buf.push(':');
            buf.extend(it.by_ref().map(|c| if c == ':' { '\0' } else { c }));
            break;
        }
        let compare = matches!(c, '<' | '>')
            && buf.ends_with(':')
            && it.peek().is_some_and(|n| !n.is_whitespace() && *n != '>')
            && matches!(
                buf.trim_end_matches(':')
                    .rsplit(':')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .replace('-', "")
                    .as_str(),
                "dm" | "da"
                    | "dc"
                    | "dr"
                    | "rc"
                    | "drc"
                    | "date"
                    | "modified"
                    | "created"
                    | "datemodified"
                    | "datecreated"
                    | "dateaccessed"
                    | "daterun"
                    | "recentchange"
                    | "size"
                    | "len"
                    | "length"
                    | "mtime"
                    | "childcount"
                    | "childfilecount"
                    | "childfoldercount"
                    | "depth"
                    | "parents"
                    | "runcount"
                    | "frn"
                    | "fsi"
                    | "inode"
                    | "width"
                    | "wide"
                    | "height"
                    | "high"
                    | "bitdepth"
                    | "year"
                    | "track"
                    | "duration"
                    | "dimensions"
                    | "dimension"
            );
        match c {
            '!' if buf.is_empty() => out.push(Token::Not),
            '|' => {
                flush(&mut out, &mut buf);
                out.push(Token::Or)
            }
            '<' | '>' if !compare => {
                flush(&mut out, &mut buf);
                out.push(if c == '<' { Token::L } else { Token::R })
            }
            ' ' | '\n' | '\t' | '\r' => flush(&mut out, &mut buf),
            _ => buf.push(c),
        }
    }
    if q {
        return Err(tr!(MissingQuote).into());
    }
    flush(&mut out, &mut buf);
    if out.len() > 2048 {
        return Err(tr!(TooManyTerms).into());
    }
    Ok(out)
}
struct Parse<'a> {
    tok: std::iter::Peekable<std::vec::IntoIter<Token>>,
    flags: Flags,
    plan: Plan,
    filters: &'a BTreeMap<String, String>,
    budget: usize,
}
impl Plan {
    pub fn intersect(mut self, other: Self) -> Self {
        self.expr = both(vec![self.expr, other.expr]);
        self.dups.extend(other.dups);
        self.limit = match (self.limit, other.limit) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self
    }
    pub fn parse(s: &str, opt: &Options, filters: &BTreeMap<String, String>) -> Result<Self, String> {
        if s.contains('\0') {
            return Err(tr!(NullCharacter).into());
        }
        if s.len() > 65536 {
            return Err(tr!(QueryTooLong).into());
        }
        let mut f = Flags::from(opt);
        let pattern = if f.regex {
            f.regex = false;
            vec![Token::Word(format!("regex:{}", s.replace(':', "\0")))]
        } else {
            tokenize(s)?
        };
        let mut p = Parse {
            tok: pattern.into_iter().peekable(),
            flags: f,
            filters,
            budget: 4096,
            plan: Plan { expr: pred(0, |_| true), dups: vec![], limit: None, now: fsearch::query::now_secs() as i64 },
        };
        let mut all = Vec::new();
        if !s.trim().is_empty() {
            all.push(p.group(0)?)
        }
        if !opt.filter.is_empty() {
            if let Some(q) = filters.get(&opt.filter) {
                all.push(p.sub(q, 1)?)
            } else {
                all.push(category(&opt.filter)?)
            }
        }
        if opt.hide_hidden {
            all.push(pred(5, |r| !r.hidden()))
        }
        if let Some(dir) = opt.within.clone() {
            all.push(within(dir))
        }
        p.plan.expr = both(all);
        Ok(p.plan)
    }
}
impl Parse<'_> {
    fn sub(&mut self, s: &str, depth: usize) -> Result<Expr, String> {
        let old = std::mem::replace(&mut self.tok, tokenize(s)?.into_iter().peekable());
        let x = self.group(depth);
        self.tok = old;
        x
    }
    fn group(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > 32 {
            return Err(tr!(Recursion).into());
        }
        let mut and = Vec::new();
        while let Some(tok) = self.tok.peek() {
            if *tok == Token::R {
                break;
            }
            let mut or = vec![self.atom(depth)?];
            while self.tok.peek() == Some(&Token::Or) {
                self.tok.next();
                or.push(self.atom(depth)?)
            }
            and.push(either(or))
        }
        if and.is_empty() {
            return Err(tr!(MissingTerm).into());
        }
        if depth == 0 && self.tok.peek().is_some() {
            return Err(tr!(ExtraClose).into());
        }
        Ok(both(and))
    }
    fn atom(&mut self, depth: usize) -> Result<Expr, String> {
        self.budget = self.budget.checked_sub(1).ok_or(tr!(ExpandedLimit))?;
        let mut not = false;
        while self.tok.peek() == Some(&Token::Not) {
            self.tok.next();
            not = !not;
        }
        let e = match self.tok.next() {
            Some(Token::L) => {
                let e = self.group(depth + 1)?;
                if self.tok.next() != Some(Token::R) {
                    return Err(tr!(MissingClose).into());
                }
                e
            }
            Some(Token::Word(w)) => {
                if let Some(m) = w.strip_suffix(':')
                    && let Some(v) = self.filters.get(m)
                {
                    self.sub(v, depth + 1)?
                } else {
                    self.term(&w, &mut not, depth)?
                }
            }
            _ => return Err(tr!(MissingOperand).into()),
        };
        Ok(if not { neg(e) } else { e })
    }
    fn term(&mut self, word: &str, not: &mut bool, depth: usize) -> Result<Expr, String> {
        let mut f = self.flags.clone();
        let mut and = Vec::new();
        let mut s = word;
        let now = self.plan.now;
        let mut modifiers_only = true;
        let (mut file_only, mut folder_only) = (false, false);
        while let Some((k, v)) = s.split_once(':') {
            let key = k.to_ascii_lowercase().replace('-', "");
            match key.as_str() {
                "not" => *not = !*not,
                "case" | "filtercase" => f.case = true,
                "nocase" | "nofiltercase" => f.case = false,
                "path" | "filterpath" => f.path = true,
                "nopath" | "nofilterpath" | "name" => f.path = false,
                "wholeword" | "ww" | "wholewords" | "filterwholeword" => f.word = true,
                "nowholeword" | "noww" | "nowholewords" | "nofilterwholeword" => f.word = false,
                "wfn" | "wholefilename" | "exact" => f.whole = true,
                "nowfn" | "nowholefilename" | "noexact" => f.whole = false,
                "regex" | "re" | "filterregex" => f.regex = true,
                "noregex" | "nofilterregex" => f.regex = false,
                "diacritics" | "filterdiacritics" => f.accents = true,
                "nodiacritics" | "nofilterdiacritics" => f.accents = false,
                "startwith" | "startswith" => f.prefix = true,
                "endwith" | "endswith" => f.suffix = true,
                "wildcards" => f.wildcard = Some(true),
                "nowildcards" => f.wildcard = Some(false),
                "ascii" => f.ascii = true,
                "utf8" | "noascii" => f.ascii = false,
                "nofileonly" => file_only = false,
                "nofolderonly" => folder_only = false,
                "file" | "files" | "nofolders" => file_only = true,
                "folder" | "folders" | "nofiles" | "dir" => folder_only = true,
                "audio" | "video" | "doc" | "image" | "pic" | "zip" | "archive" | "code" | "font" | "exe" | "link" => {
                    and.push(category(&key)?)
                }
                "limit" | "count" => {
                    self.plan.limit = Some(v.parse::<usize>().map_err(|_| tr!(InvalidCount))?);
                    s = "";
                    break;
                }
                "dupe" | "namepartdupe" | "dupenamepart" | "sizedupe" | "dupesize" | "datemodifieddupe" | "dmdupe"
                | "dupedm" | "datecreateddupe" | "dcdupe" | "dupedc" | "dateaccesseddupe" | "dadupe" | "dupeda"
                | "attribdupe" | "attributedupe" | "attributesdupe" | "dupeattrib" | "hashdupe" => {
                    let d = match key.as_str() {
                        "dupe" => Dup::Name,
                        "namepartdupe" | "dupenamepart" => Dup::Stem,
                        "sizedupe" | "dupesize" => Dup::Size,
                        "dmdupe" | "dupedm" | "datemodifieddupe" => Dup::Modified,
                        "dcdupe" | "dupedc" | "datecreateddupe" => Dup::Created,
                        "dadupe" | "dupeda" | "dateaccesseddupe" => Dup::Accessed,
                        "hashdupe" => Dup::Hash,
                        _ => Dup::Flags,
                    };
                    self.plan.dups.push((d, *not));
                    *not = false;
                }
                _ => {
                    modifiers_only = false;
                    if let Some(c) = field(&key, v, f.clone(), now)? {
                        and.push(c);
                        s = "";
                    }
                    break;
                }
            }
            s = v;
        }
        if file_only {
            and.push(category("file")?)
        }
        if folder_only {
            and.push(category("folder")?)
        }
        if modifiers_only && s.is_empty() && word.ends_with(':') && self.tok.peek() == Some(&Token::L) {
            self.tok.next();
            let outer = std::mem::replace(&mut self.flags, f.clone());
            let group = self.group(depth + 1);
            self.flags = outer;
            and.push(group?);
            if self.tok.next() != Some(Token::R) {
                return Err(tr!(MissingClose).into());
            }
        }
        if !s.is_empty() {
            let mut text = expand(s);
            if !f.regex && (text.contains('/') || text.contains('\\')) {
                f.path = true;
                text = text.replace('\\', "/");
            }
            if !f.regex && text.starts_with('~') {
                text = text.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1)
            }
            let m = Text::new(&text, f)?;
            if m.f.path {
                let mut expr = pred(4, {
                    let t = m.clone();
                    move |r| t.yes(r.path())
                });
                if m.rx.is_none() && !m.f.suffix && !m.f.whole && m.literal.ends_with('/') && !m.f.no_punct {
                    expr.indexed = Some(Indexed::Parent(m, true))
                }
                and.push(expr)
            } else {
                let t = m.clone();
                and.push(Expr {
                    cost: 1,
                    indexed: Some(Indexed::Name(m.clone())),
                    seed: Some(m),
                    simple: true,
                    check: Arc::new(move |r| t.yes(r.name)),
                })
            }
        }
        Ok(both(and))
    }
}
fn category(key: &str) -> Result<Expr, String> {
    let k = match key {
        "pic" | "picture" => "image",
        "zip" | "compressed" => "archive",
        "dir" | "d" => "folder",
        "f" => "file",
        "symlink" | "l" => "link",
        "document" => "doc",
        other => other,
    };
    if k == "folder" {
        return Ok(pred(1, |r| r.folder()).indexed(Indexed::Kind(1)));
    }
    if k == "file" {
        return Ok(pred(1, |r| !r.folder()).indexed(Indexed::Kind(0)));
    }
    if k == "link" {
        return Ok(pred(1, |r| r.kind() & 3 == 2).indexed(Indexed::Kind(2)));
    }
    if k == "app" {
        return Ok(pred(1, |r| r.folder() && ext(r.name).eq_ignore_ascii_case("app")));
    }
    let Some((_, _, values)) = TYPES.iter().find(|(v, _, _)| *v == k) else {
        return Err(tr!(UnknownType, key));
    };
    let exe = k == "exe";
    let exts = values.split_whitespace().collect::<Vec<_>>();
    let mut result = pred(2, move |r| {
        let x = ext(r.name);
        (!r.folder() || exe && x.eq_ignore_ascii_case("app")) && exts.iter().any(|v| v.eq_ignore_ascii_case(x))
    });
    if !exe {
        result.indexed = Some(Indexed::Extensions(values.split_whitespace().map(str::to_owned).collect(), false))
    }
    Ok(result)
}
fn within(dir: std::path::PathBuf) -> Expr {
    let dir: std::path::PathBuf = dir.components().collect();
    let tree = Indexed::Within(dir.clone());
    pred(1, move |r| r.c.under(r.id, &dir)).indexed(tree)
}
fn shell_directory(s: &str) -> Result<std::path::PathBuf, String> {
    use std::path::PathBuf;
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or(tr!(MissingHome))?;
    Ok(match s.trim().to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
        "profile" | "home" | "userprofile" | "个人" => home,
        "downloads" | "download" | "下载" => home.join("Downloads"),
        "documents" | "personal" | "mydocuments" | "文稿" => home.join("Documents"),
        "desktop" | "desktopdirectory" | "桌面" => home.join("Desktop"),
        "pictures" | "mypictures" | "图片" => home.join("Pictures"),
        "music" | "mymusic" | "音乐" => home.join("Music"),
        "videos" | "myvideo" | "movies" | "影片" => home.join("Movies"),
        "library" | "资料库" => home.join("Library"),
        "appdata" | "localappdata" => home.join("Library/Application Support"),
        "trash" | "recyclebinfolder" | "废纸篓" => home.join(".Trash"),
        "applications" | "programfiles" | "programs" | "应用程序" => PathBuf::from("/Applications"),
        "volumes" | "外接盘" => PathBuf::from("/Volumes"),
        _ => return Err(tr!(UnknownLocation, s)),
    })
}
/// An incomplete directory has a known lower bound, not an exact size.
/// A finite upper bound cannot be proven until enumeration is complete.
#[inline]
pub(crate) fn matches_size(t: fsearch::sizes::Total, s: Span) -> bool {
    if t.partial && s.1 != i64::MAX {
        return false;
    }
    t.bytes >= s.0.max(0) as u64 && (s.1 == i64::MAX || s.1 >= 0 && t.bytes <= s.1 as u64)
}
/// Stable for one query. Slot zero is the startup disk in automatic mode.
/// More specific mounted branches always override the containing root.
pub fn sources() -> Vec<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    fsearch::roots::paths()
        .iter()
        .chain(fsearch::volumes::external_roots().iter())
        .map(|p| std::path::PathBuf::from(std::ffi::OsStr::from_bytes(p)))
        .collect()
}
fn in_range(t: i64, s: Span) -> bool {
    t >= s.0 && t <= s.1
}

fn field(key: &str, v: &str, mut f: Flags, now: i64) -> Result<Option<Expr>, String> {
    let k = key.to_owned();
    let text = expand(v);
    let v = text.as_str();
    let e = match key {
        "shell" => within(shell_directory(v)?),
        "ext" | "extension" => {
            let exts = v
                .split([',', ';', '|'])
                .map(|s| crate::matcher::fold(s.trim().trim_start_matches('.'), &f))
                .collect::<Vec<_>>();
            let indexed = (!f.case && !f.no_space && !f.no_punct && !f.accents && exts.iter().all(|s| !s.is_empty()))
                .then(|| Indexed::Extensions(exts.clone(), true));
            let mut e = pred(1, move |r| {
                if r.folder() {
                    return false;
                }
                let candidate = ext(r.name);
                if candidate.is_ascii() && !f.no_space && !f.no_punct {
                    exts.iter().any(|x| if f.case { x == candidate } else { x.eq_ignore_ascii_case(candidate) })
                } else {
                    exts.contains(&crate::matcher::fold(candidate, &f))
                }
            });
            e.indexed = indexed;
            e
        }
        "kind" => category(&v.to_lowercase())?,
        "type" => {
            let mut choices = Vec::new();
            for t in v.split([',', ';']) {
                if let Ok(e) = category(&t.to_lowercase()) {
                    choices.push(e)
                } else {
                    let m = Text::new(t, f.clone())?;
                    choices.push(pred(12, move |r| m.yes(ext(r.name)) || r.prop("type").is_some_and(|s| m.yes(s))))
                }
            }
            either(choices)
        }
        "size" => {
            let s = dates::span(v, dates::bytes)?;
            pred(2, move |r| matches_size(r.c.total(r.id), s)).indexed(Indexed::Size(s))
        }
        "fsi" => {
            let s = dates::span(v, dates::number)?;
            let mut roots =
                sources().into_iter().enumerate().map(|(i, p)| (p, in_range(i as i64, s))).collect::<Vec<_>>();
            roots.sort_by_key(|(p, _)| p.components().count());
            let roots = Arc::<[_]>::from(roots);
            let tree = Indexed::Sources(roots.clone());
            pred(3, move |r| {
                !r.offline()
                    && roots.iter().rev().find(|(p, _)| Path::new(r.path()).starts_with(p)).is_some_and(|(_, yes)| *yes)
            })
            .indexed(tree)
        }
        "len" | "length" | "parents" | "depth" | "runcount" | "frn" | "inode" => {
            let s = dates::span(v, dates::number)?;
            pred(if key == "len" { 2 } else { 6 }, move |r| {
                let n = match k.as_str() {
                    "len" | "length" => if f.path { r.path() } else { r.name }.encode_utf16().count() as i64,
                    "runcount" => r.runs.get(r.path()).map_or(0, |x| x.count as i64),
                    "frn" | "inode" => {
                        use std::os::unix::fs::MetadataExt;
                        if r.offline() {
                            return false;
                        }
                        if let Some(b) = &r.c.base
                            && r.id < r.c.offset
                            && r.kind() & 3 == 0
                        {
                            let id = b.file_identity(r.id).ino;
                            if id != 0 {
                                return in_range(id as i64, s);
                            }
                        }
                        let Ok(m) = std::fs::symlink_metadata(r.path()) else { return false };
                        m.ino() as i64
                    }
                    _ => r.path().split(['/', '\\']).filter(|s| !s.is_empty()).count().saturating_sub(1) as i64,
                };
                in_range(n, s)
            })
        }
        "mtime" => {
            let s = dates::span(v, dates::age)?;
            pred(2, move |r| in_range(now - r.c.modified(r.id), s))
        }
        "dm" | "date" | "modified" | "datemodified" | "date-modified" | "dc" | "created" | "datecreated"
        | "date-created" | "da" | "dateaccessed" | "date-accessed" | "dr" | "daterun" | "rc" | "recentchange"
        | "drc" => {
            let s = dates::span(v, |v| dates::date(v, now))?;
            let is_modified = matches!(key, "dm" | "date" | "datemodified" | "modified" | "date-modified");
            let mut e = pred(if is_modified { 2 } else { 7 }, move |r| {
                let t = match k.as_str() {
                    "dc" | "created" | "datecreated" | "date-created" => r.stat().created,
                    "da" | "dateaccessed" | "date-accessed" => r.stat().accessed,
                    "dr" | "daterun" => r.runs.get(r.path()).map_or(0, |x| x.last),
                    "rc" | "recentchange" | "drc" => {
                        use std::os::unix::fs::MetadataExt;
                        if r.offline() {
                            return false;
                        }
                        let Ok(m) = std::fs::symlink_metadata(r.path()) else { return false };
                        m.ctime()
                    }
                    _ => r.c.modified(r.id),
                };
                t != 0 && in_range(t, s)
            });
            if is_modified {
                e.indexed = Some(Indexed::Modified(s))
            }
            e
        }
        "in" | "parent" | "infolder" | "nosubfolders" => {
            let dir = v.replace('\\', "/");
            let dir = dir
                .strip_prefix('~')
                .map(|x| format!("{}{x}", std::env::var("HOME").unwrap_or_default()))
                .unwrap_or(dir);
            let d = dir.trim_end_matches('/');
            if key == "in" {
                let mut f = f;
                f.prefix = true;
                let m = Text::new(&format!("{d}/"), f)?;
                let t = m.clone();
                let e = pred(4, move |r| m.yes(r.path()));
                if t.rx.is_none() && !t.f.no_punct && !t.f.whole && !t.f.suffix {
                    e.indexed(Indexed::Parent(t, true))
                } else {
                    e
                }
            } else {
                f.whole = true;
                let m = Text::new(if d.is_empty() { "/" } else { d }, f)?;
                let t = m.clone();
                pred(4, move |r| m.yes(&split(r.path()).0.replace('\\', "/"))).indexed(Indexed::Parent(t, false))
            }
        }
        "empty" => pred(3, |r| {
            r.folder()
                && !r.c.total(r.id).partial
                && r.c.total(r.id).bytes == 0
                && r.c.children(r.id, r.path(), |_| true) == 0
        }),
        "partial" | "incomplete" => pred(2, |r| r.c.total(r.id).partial),
        "root" => pred(3, |r| {
            let d = split(r.path()).0;
            d == "/" || d.ends_with(':') || fsearch::roots::paths().iter().any(|p| p == d.as_bytes())
        }),
        "hidden" => {
            let want = !matches!(v, "no" | "0" | "false");
            pred(5, move |r| r.hidden() == want)
        }
        "child" => {
            let m = Text::new(v, f)?;
            pred(5, move |r| r.folder() && r.c.children(r.id, r.path(), |i| r.c.with_name(i, |name| m.yes(name))) != 0)
        }
        "childcount" | "childfilecount" | "childfoldercount" => {
            let s = dates::span(v, dates::number)?;
            pred(5, move |r| {
                r.folder()
                    && (s.1 == i64::MAX || !r.c.total(r.id).partial)
                    && in_range(
                        r.c.children(r.id, r.path(), |i| {
                            let dir = r.c.kind(i) & 3 == 1;
                            match k.as_str() {
                                "childfoldercount" => dir,
                                "childfilecount" => !dir,
                                _ => true,
                            }
                        }) as i64,
                        s,
                    )
            })
        }
        "attributes" | "attribute" | "attrib" => {
            let mut wanted = 0u32;
            let mut reject = 0;
            let mut yes = true;
            for c in v.to_ascii_lowercase().chars() {
                let bit = match c {
                    '!' => {
                        yes = false;
                        continue;
                    }
                    'h' => 2,
                    'r' => 1,
                    'a' => 32,
                    'd' => 16,
                    'l' => 1024,
                    's' => 4,
                    'i' => 8192,
                    'c' => 2048,
                    'e' => 16384,
                    'o' => 4096,
                    't' => 256,
                    'p' => 512,
                    'n' => 128,
                    _ => return Err(tr!(UnknownAttribute, c)),
                };
                if yes {
                    wanted |= bit
                } else {
                    reject |= bit;
                    yes = true
                }
            }
            pred(6, move |r| {
                let flags = if (wanted | reject) & 1 != 0 {
                    r.stat().flags()
                } else if r.offline() {
                    r.c.extra[(r.id - r.c.offset) as usize].flags()
                } else {
                    let base = if r.folder() {
                        16
                    } else if r.kind() & 3 == 2 {
                        1024
                    } else {
                        32
                    };
                    if r.kind() & 4 != 0 || r.name.starts_with('.') { base | 2 } else { base }
                };
                flags & wanted == wanted && flags & reject == 0
            })
        }
        "filelist" => {
            f.whole = true;
            let list: Vec<_> = v.split('|').map(|s| Text::new(s, f.clone())).collect::<Result<_, _>>()?;
            pred(4, move |r| list.iter().any(|m| m.yes(r.name) || m.yes(r.path())))
        }
        "filelistfilename" => {
            let m = Text::new(v, f)?;
            pred(2, move |r| r.offline() && m.yes(&r.c.extra[(r.id - r.c.offset) as usize].source))
        }
        "width" | "wide" | "height" | "high" | "bitdepth" | "year" | "track" | "duration" => {
            let key = match key {
                "wide" => "width",
                "high" => "height",
                other => other,
            }
            .to_owned();
            let s = dates::span(v, dates::number)?;
            pred(12, move |r| r.prop(&key).and_then(|s| s.parse::<f64>().ok()).is_some_and(|n| in_range(n as i64, s)))
        }
        "dimension" | "dimensions" => {
            let (w, h) = v.split_once(['x', 'X', '×']).ok_or(tr!(DimensionSyntax))?;
            let a = dates::span(w, dates::number)?;
            let b = dates::span(h, dates::number)?;
            pred(12, move |r| {
                r.prop("width").and_then(|v| v.parse().ok()).is_some_and(|w| in_range(w, a))
                    && r.prop("height").and_then(|v| v.parse().ok()).is_some_and(|h| in_range(h, b))
            })
        }
        "orientation" => {
            let want = match v.to_lowercase().as_str() {
                "landscape" | "l" | "横向" => 1,
                "portrait" | "p" | "纵向" => -1,
                "square" | "s" | "正方形" => 0,
                _ => return Err(tr!(OrientationSyntax).into()),
            };
            pred(12, move |r| {
                let val = |k| r.prop(k).and_then(|v| v.parse::<i64>().ok());
                if let (Some(w), Some(h)) = (val("width"), val("height")) { (w - h).signum() == want } else { false }
            })
        }
        "title" | "artist" | "album" | "genre" | "comment" | "tag" => {
            let m = Text::new(v, f)?;
            pred(12, move |r| r.prop(&k).is_some_and(|s| m.yes(s)))
        }
        "content" | "utf8content" | "ansicontent" | "contenta" | "wcharcontent" | "unicodecontent" | "contentw"
        | "utf16content" | "utf16lecontent" | "utf16becontent" | "contentregex" => {
            if v.is_empty() {
                return Err(tr!(MissingContent).into());
            }
            if key == "contentregex" {
                f.regex = true
            }
            f.wildcard = Some(false);
            let m = Text::new(v, f)?;
            pred(20, move |r| !r.offline() && r.kind() & 3 == 0 && search_file(r, &m, &k))
        }
        "git" | "grep" | "sym" | "symbol" => return Err(tr!(FuzzyRequired, key)),
        _ => return Ok(None),
    };
    Ok(Some(e))
}
fn search_file(item: &Item<'_>, m: &Text, key: &str) -> bool {
    let path = item.path();
    if item.cancel.stale() || !crate::allowed(Path::new(path)) {
        return false;
    }
    let hit = |i: usize, s: &str| {
        if !m.yes(s) {
            return false;
        }
        let _ = item.snippet.set((i + 1, s.trim().chars().take(350).collect()));
        true
    };
    if key == "content" && ext(path).eq_ignore_ascii_case("pdf") {
        return crate::meta::pdf(path)
            .is_some_and(|v| v.lines().enumerate().take_while(|_| !item.cancel.stale()).any(|(i, line)| hit(i, line)));
    }
    let Some(file) = fsearch::content::open_regular(path.as_bytes()) else { return false };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let Ok(head) = reader.fill_buf() else { return false };
    let be = key == "utf16becontent" || (key == "content" && head.starts_with(&[0xfe, 0xff]));
    let utf16 = be
        || matches!(key, "wcharcontent" | "unicodecontent" | "contentw" | "utf16content" | "utf16lecontent")
        || (key == "content" && head.starts_with(&[0xff, 0xfe]));
    if utf16 {
        let mut i = 0;
        let mut line = Vec::new();
        let mut pair = [0; 2];
        while reader.read_exact(&mut pair).is_ok() {
            if line.len() % 4096 == 0 && item.cancel.stale() {
                return false;
            }
            let u = if be { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) };
            if u == 0xfeff && line.is_empty() {
                continue;
            }
            if u == 10 {
                if hit(i, &String::from_utf16_lossy(&line)) {
                    return true;
                }
                i += 1;
                line.clear()
            } else {
                line.push(u);
                if line.len() > 8 * 1024 * 1024 {
                    return false;
                }
            }
        }
        return !line.is_empty() && hit(i, &String::from_utf16_lossy(&line));
    }
    if head.iter().take(8192).any(|b| *b == 0) {
        return false;
    }
    let mut line = Vec::new();
    for i in 0.. {
        if item.cancel.stale() {
            return false;
        }
        line.clear();
        match reader.by_ref().take(16 * 1024 * 1024 + 1).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return false,
            _ => {}
        }
        if line.len() > 16 * 1024 * 1024 {
            return false;
        }
        let s = if matches!(key, "contenta" | "ansicontent") {
            std::borrow::Cow::Owned(line.iter().map(|b| char::from(*b)).collect::<String>())
        } else {
            String::from_utf8_lossy(&line)
        };
        if hit(i, s.trim_start_matches('\u{feff}').trim_end_matches(['\n', '\r'])) {
            return true;
        }
    }
    false
}
