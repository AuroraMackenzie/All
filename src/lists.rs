use crate::{catalog::Row, dates};
use all_locale::tr;
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::Path,
};
/// CSV records with quoted line breaks, doubled quotes and a UTF-8 BOM.
fn records(s: &str, mut ingest: impl FnMut(Vec<String>) -> Result<(), String>) -> Result<(), String> {
    let s = s.trim_start_matches('\u{feff}');
    let (mut fields, mut val) = (Vec::new(), String::new());
    let mut quote = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quote && it.peek() == Some(&'"') => {
                it.next();
                val.push('"')
            }
            '"' if quote || val.is_empty() => quote = !quote,
            ',' if !quote => fields.push(std::mem::take(&mut val)),
            '\n' | '\r' if !quote => {
                if c == '\r' && it.peek() == Some(&'\n') {
                    it.next();
                }
                fields.push(std::mem::take(&mut val));
                ingest(std::mem::take(&mut fields))?
            }
            _ => val.push(c),
        }
    }
    if quote {
        return Err(tr!(UnclosedQuote).into());
    }
    if !val.is_empty() || !fields.is_empty() {
        fields.push(val);
        ingest(fields)?
    }
    Ok(())
}

#[cfg(test)]
fn parse(s: &str) -> Result<Vec<Vec<String>>, String> {
    let mut out = Vec::new();
    records(s, |fields| {
        out.push(fields);
        Ok(())
    })?;
    Ok(out)
}
struct Columns {
    file: usize,
    size: Option<usize>,
    modified: Option<usize>,
    created: Option<usize>,
    attr: Option<usize>,
    access: Option<usize>,
}
impl Columns {
    fn from_header(header: &[String]) -> Result<Self, String> {
        let col = |key: &str| header.iter().rposition(|s| s.trim().eq_ignore_ascii_case(key));
        Ok(Self {
            file: col("filename").or_else(|| col("path")).ok_or(tr!(MissingFilename))?,
            size: col("Size"),
            modified: col("Date Modified"),
            created: col("Date Created"),
            attr: col("Attributes"),
            access: col("Date Accessed"),
        })
    }
    fn row(&self, p: &Path, v: &[String], i: usize) -> Result<Option<Row>, String> {
        let get = |idx: Option<usize>| idx.and_then(|k| v.get(k)).map_or("", String::as_str);
        let raw = get(Some(self.file));
        if raw.is_empty() {
            return Ok(None);
        }
        let unix = raw.starts_with('/');
        let mut path = if unix { raw.trim_end_matches('/') } else { raw.trim_end_matches(['/', '\\']) }.to_string();
        if path.is_empty() {
            path = "/".into()
        }
        if !path.starts_with(['/', '\\']) && !path.contains("://") && path.as_bytes().get(1) != Some(&b':') {
            path = p.parent().unwrap_or(Path::new(".")).join(path.replace('\\', "/")).to_string_lossy().into_owned()
        }
        let a = get(self.attr).trim();
        let attributes = if let Some(t) = a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")) {
            u32::from_str_radix(t, 16).ok()
        } else {
            a.parse().ok()
        }
        .unwrap_or(0);
        let kind = if attributes & 16 != 0 || raw.ends_with('/') || !unix && raw.ends_with('\\') {
            1
        } else if attributes & 1024 != 0 {
            2
        } else {
            0
        } | if attributes & 2 != 0 { 4 } else { 0 };
        let time = |idx| dates::parse_time(get(idx)).unwrap_or(0);
        let bytes = get(self.size).trim();
        let size = if bytes.is_empty() { 0 } else { bytes.parse::<u64>().map_err(|_| tr!(InvalidSize, i))? };
        Ok(Some(Row {
            path,
            kind,
            size,
            partial: bytes.is_empty(),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.access),
            attributes,
            ..Default::default()
        }))
    }
}
/// Decode a JSON array one object at a time. No second full Vec<Row> is
/// retained while deduplicating or waiting for the user to cancel.
struct Stream<F>(F);
impl<'de, F: FnMut(Row) -> Result<(), String>> serde::de::Visitor<'de> for Stream<F> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(tr!(ObjectArray))
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
        while let Some(row) = seq.next_element::<Row>()? {
            (self.0)(row).map_err(serde::de::Error::custom)?
        }
        Ok(())
    }
}
pub fn load(p: &Path) -> Result<Vec<Row>, String> {
    load_with(p, |_| true)
}
pub fn load_with(p: &Path, mut keep_going: impl FnMut(usize) -> bool) -> Result<Vec<Row>, String> {
    let check = |ok: bool| if ok { Ok(()) } else { Err(String::from(tr!(ReadCancelled))) };
    check(keep_going(0))?;
    let format = p.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let mut out = Vec::new();
    let source = p.to_string_lossy().into_owned();
    let mut count = 0;
    {
        let mut seen = HashMap::new();
        let mut append = |mut row: Row| -> Result<(), String> {
            if row.path.is_empty() || row.path.contains('\0') {
                return Err(tr!(InvalidListPath).into());
            }
            // A serialized row is always inert, regardless of its source field.
            count += 1;
            check(keep_going(count))?;
            row.source.clone_from(&source);
            let id = *seen.entry(row.path.clone()).or_insert(out.len());
            if id == out.len() {
                out.push(row)
            } else {
                out[id] = row
            }
            Ok(())
        };
        if matches!(format.as_str(), "jsonl" | "txt") {
            use std::io::BufRead;
            let f = fs::File::open(p).map_err(|e| e.to_string())?;
            let header = Columns::from_header(&["Filename".into()])?;
            let mut reader = std::io::BufReader::new(f);
            let mut line = String::new();
            let mut n = 0;
            while reader.read_line(&mut line).map_err(|e| e.to_string())? != 0 {
                n += 1;
                let input = line.trim_end_matches(['\r', '\n']);
                let input = if n == 1 { input.trim_start_matches('\u{feff}') } else { input };
                if format == "txt" {
                    if let Some(r) = header.row(p, &[input.into()], n)? {
                        append(r)?
                    }
                } else if !input.trim().is_empty() {
                    append(serde_json::from_str(input).map_err(|e| tr!(LineError, n, e))?)?
                }
                line.clear();
            }
        } else {
            let bytes = fs::read_to_string(p).map_err(|e| e.to_string())?;
            let s = bytes.trim_start_matches('\u{feff}');
            if format == "json" {
                use serde::Deserializer;
                let mut de = serde_json::Deserializer::from_str(s);
                de.deserialize_seq(Stream(append)).map_err(|e| e.to_string())?;
                de.end().map_err(|e| e.to_string())?;
            } else {
                let mut columns: Option<Columns> = None;
                let mut i = 0;
                records(s, |fields| {
                    if let Some(h) = &columns {
                        i += 1;
                        if let Some(row) = h.row(p, &fields, i)? {
                            append(row)?
                        }
                    } else {
                        columns = Some(Columns::from_header(&fields)?)
                    }
                    Ok(())
                })?;
                if columns.is_none() {
                    return Err(tr!(EmptyList).into());
                }
            }
        }
    }
    // Only build an accumulator for folders actually missing their size.
    // EFU has no device+inode information. These are listed-path subtotals,
    // never a claim that a complete unique disk total could be reconstructed.
    if !matches!(format.as_str(), "json" | "jsonl") {
        let mut totals: HashMap<String, u64> =
            out.iter().filter(|r| r.folder() && r.partial).map(|r| (r.path.clone(), 0)).collect();
        if !totals.is_empty() {
            for (k, r) in out.iter().enumerate() {
                if k.is_multiple_of(1024) {
                    check(keep_going(count))?
                }
                if r.kind & 3 != 0 {
                    continue;
                }
                let unix = r.path.starts_with('/');
                for (i, ch) in r.path.char_indices() {
                    if (ch == '/' || !unix && ch == '\\')
                        && (i != 0 || unix)
                        && let Some(t) = totals.get_mut(&r.path[..i.max(1)])
                    {
                        *t = t.saturating_add(r.size)
                    }
                }
            }
            for r in out.iter_mut().filter(|r| r.folder() && r.partial) {
                r.size = totals.get(&r.path).copied().unwrap_or(0)
            }
        }
    }
    check(keep_going(count))?;
    Ok(out)
}
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn filetime(n: i64) -> String {
    if n == 0 { String::new() } else { format!("{}", (n as i128 + 11644473600) * 10_000_000) }
}
pub fn export(p: &Path, rows: impl IntoIterator<Item = Row>) -> Result<usize, String> {
    write_rows(p, rows, false, |_| true)
}
/// Called from the app's file worker and the command-line export. The
/// callback can cancel at any point up to the atomic rename.
pub fn export_results(
    p: &Path,
    rows: impl IntoIterator<Item = Row>,
    keep_going: impl FnMut(usize) -> bool,
) -> Result<usize, String> {
    write_rows(p, rows, true, keep_going)
}
fn write_rows(
    p: &Path,
    rows: impl IntoIterator<Item = Row>,
    details: bool,
    mut keep_going: impl FnMut(usize) -> bool,
) -> Result<usize, String> {
    let mut checkpoint =
        |n| if keep_going(n) { Ok(()) } else { Err(io::Error::new(io::ErrorKind::Interrupted, tr!(ExportCancelled))) };
    let format = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !matches!(format.as_str(), "efu" | "csv" | "txt" | "json" | "jsonl") {
        return Err(tr!(SupportedFormats).into());
    }
    let tmp = p.with_extension(format!("{}.part", std::process::id()));
    use std::os::unix::fs::OpenOptionsExt;
    let f = fs::OpenOptions::new().mode(0o600).write(true).create_new(true).open(&tmp).map_err(|e| e.to_string())?;
    let mut w = io::BufWriter::new(f);
    let result = (|| -> io::Result<usize> {
        let mut n = 0;
        if matches!(format.as_str(), "efu" | "csv") {
            w.write_all(b"\xef\xbb\xbfFilename,Size,Date Modified,Date Created,Attributes")?;
            if format == "csv" {
                w.write_all(b",Date Accessed")?
            }
            w.write_all(b"\r\n")?;
        }
        if format == "json" {
            w.write_all(b"[\n")?
        }
        for mut r in rows {
            checkpoint(n)?;
            if details && format != "txt" {
                r.optional_fields()
            }
            match format.as_str() {
                "json" => {
                    if n > 0 {
                        w.write_all(b",\n")?
                    }
                    serde_json::to_writer(&mut w, &r)?;
                }
                "txt" => writeln!(w, "{}", r.path)?,
                "jsonl" => {
                    serde_json::to_writer(&mut w, &r)?;
                    w.write_all(b"\n")?
                }
                "efu" | "csv" => write!(
                    w,
                    "{},{},{},{},{}{}\r\n",
                    quote(&r.path),
                    if r.partial { String::new() } else { r.size.to_string() },
                    filetime(r.modified),
                    filetime(r.created),
                    r.flags(),
                    if format == "csv" { format!(",{}", filetime(r.accessed)) } else { String::new() }
                )?,
                _ => return Err(io::Error::other(tr!(SupportedFormats))),
            }
            n += 1;
        }
        if format == "json" {
            w.write_all(b"\n]\n")?
        }
        checkpoint(n)?;
        w.flush()?;
        w.get_ref().sync_data()?;
        checkpoint(n)?;
        fs::rename(&tmp, p)?;
        Ok(n)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted() {
        assert_eq!(parse("\u{feff}a,b\r\n\"a,b\",\"c\"\"d\ne\"").unwrap()[1], vec!["a,b", "c\"d\ne"]);
        assert!(parse("\"unfinished").is_err())
    }
}
