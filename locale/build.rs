//! Validate all message catalogs at build time. The shipped app performs
//! no JSON I/O or dictionary lookups when drawing a row.
use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf};

fn fields(text: &str) -> Vec<usize> {
    let mut fields: Vec<usize> = text
        .split('{')
        .skip(1)
        .filter_map(|part| {
            let (number, _) = part.split_once('}')?;
            number.parse().ok()
        })
        .collect();
    fields.sort_unstable();
    fields
}

fn main() {
    println!("cargo:rerun-if-changed=translations");
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("translations");
    let languages = fs::read_to_string(base.join("languages.txt")).unwrap();
    let mut ids = Vec::<String>::new();
    let mut names = Vec::new();
    let mut codes = Vec::new();
    let mut catalogs = Vec::<BTreeMap<String, String>>::new();
    for line in languages.lines().filter(|s| !s.is_empty()) {
        let mut it = line.split('\t');
        let (id, code, name) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        assert!(it.next().is_none());
        let file = base.join(format!("{code}.json"));
        let bytes = fs::read(&file).unwrap_or_else(|e| panic!("missing catalog {code} · {e}"));
        let entries: BTreeMap<String, String> = serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{code} {e}"));
        for (key, value) in &entries {
            assert!(!value.trim().is_empty() && !value.contains('\0'), "{code} {key} invalid text");
            assert!(key.chars().all(|c| c.is_ascii_alphanumeric()), "invalid key {key}");
            let slots = fields(value);
            assert_eq!(slots, (0..slots.len()).collect::<Vec<_>>(), "{key} {code}: incomplete arguments");
            if let Some(en) = catalogs.first() {
                assert_eq!(
                    slots,
                    fields(en.get(key).unwrap_or_else(|| panic!("unknown {key}"))),
                    "{code} {key} argument mismatch"
                )
            }
        }
        if let Some(en) = catalogs.first() {
            assert!(entries.keys().eq(en.keys()), "{code} keys do not match");
        }
        assert!(!codes.contains(&code));
        codes.push(code);
        ids.push(id.into());
        names.push(name);
        catalogs.push(entries);
    }
    assert_eq!(codes[0], "en");
    let n = catalogs.len();
    let keys = catalogs[0].keys().cloned().collect::<Vec<_>>();
    let mut generated = String::new();
    writeln!(
        generated,
        "#[derive(Clone,Copy,Debug,PartialEq,Eq,Default)] #[repr(u8)] pub enum Language {{ #[default] {} }}",
        ids.join(",")
    )
    .unwrap();
    writeln!(generated, "pub const LANGUAGES: [Language;{n}] = [Language::{}];", ids.join(", Language::")).unwrap();
    writeln!(generated, "const NAMES: [&str;{n}] = {names:?};").unwrap();
    writeln!(generated, "const CODES: [&str;{n}] = {codes:?};").unwrap();
    writeln!(generated, "#[derive(Clone,Copy,Debug,PartialEq,Eq)] #[repr(u16)] pub enum Key {{ {} }}", keys.join(","))
        .unwrap();
    writeln!(generated, "pub const MESSAGE_COUNT:usize={};", keys.len()).unwrap();
    writeln!(generated, "static MESSAGES: [[&str;MESSAGE_COUNT];{n}] = [").unwrap();
    for messages in &catalogs {
        writeln!(generated, "{:?},", messages.values().collect::<Vec<_>>()).unwrap();
    }
    generated.push_str("];\n");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build output")).join("catalog.rs"), generated)
        .unwrap();
}
