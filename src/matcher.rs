//! Literal and wildcard predicates. A cheap byte test is a fast path only
//! when folding cannot alter the match, including HFS-decomposed names.
use crate::config::Options;
use all_locale::tr;
use regex::{Regex, RegexBuilder};
use std::borrow::Cow;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
#[derive(Clone, Default)]
pub struct Flags {
    pub case: bool,
    pub word: bool,
    pub whole: bool,
    pub regex: bool,
    pub path: bool,
    pub accents: bool,
    pub no_space: bool,
    pub no_punct: bool,
    pub wildcard: Option<bool>,
    pub prefix: bool,
    pub suffix: bool,
    pub ascii: bool,
}
impl From<&Options> for Flags {
    fn from(o: &Options) -> Self {
        Self {
            case: o.case,
            prefix: o.prefix,
            suffix: o.suffix,
            word: o.word,
            regex: o.regex,
            path: o.path,
            accents: o.accents,
            no_space: o.no_space,
            no_punct: o.no_punct,
            ..Default::default()
        }
    }
}
pub fn fold(s: &str, f: &Flags) -> String {
    let mut t = if f.accents {
        s.nfc().collect::<String>()
    } else {
        s.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>()
    };
    if f.no_space || f.no_punct {
        t.retain(|c| !(f.no_space && c.is_whitespace() || f.no_punct && !c.is_alphanumeric() && !c.is_whitespace()))
    }
    if !f.case {
        t = t.to_lowercase().replace('ß', "ss").replace('ς', "σ");
    }
    t
}
#[derive(Clone)]
pub struct Text {
    pub f: Flags,
    pub literal: String,
    pub rx: Option<Regex>,
}
impl Text {
    pub fn new(s: &str, mut f: Flags) -> Result<Self, String> {
        if f.prefix && f.suffix {
            f.whole = true
        }
        let raw = f.regex;
        let wildcard = !raw && f.wildcard.unwrap_or_else(|| s.contains(['*', '?']));
        if wildcard
            && !s.contains('?')
            && s.bytes().filter(|b| *b == b'*').count() == 1
            && !f.word
            && !f.prefix
            && !f.suffix
        {
            if let Some(s) = s.strip_prefix('*') {
                f.whole = false;
                f.suffix = true;
                f.wildcard = Some(false);
                return Self::new(s, f);
            }
            if let Some(s) = s.strip_suffix('*') {
                f.whole = false;
                f.prefix = true;
                f.wildcard = Some(false);
                return Self::new(s, f);
            }
        }
        let mut literal = if raw || wildcard { String::new() } else { fold(s, &f) };
        let rx = if raw || wildcard || f.word {
            let mut pattern = if raw {
                s.to_owned()
            } else if wildcard {
                let mut a = String::new();
                let mut piece = String::new();
                let flush = |piece: &mut String, a: &mut String| {
                    a.push_str(&regex::escape(&fold(piece, &f)));
                    piece.clear()
                };
                for c in s.chars() {
                    match c {
                        '*' | '?' => {
                            flush(&mut piece, &mut a);
                            a.push_str(if c == '*' { "(?s:.*)" } else { "(?s:.)" })
                        }
                        _ => piece.push(c),
                    }
                }
                flush(&mut piece, &mut a);
                f.whole = true;
                a
            } else {
                regex::escape(&literal)
            };
            if f.word {
                pattern = format!(r"\b(?:{pattern})\b")
            }
            if f.whole || f.prefix {
                pattern = format!(r"\A(?:{pattern})")
            }
            if f.whole || f.suffix {
                pattern = format!(r"(?:{pattern})\z")
            }
            if raw {
                literal.clear();
            }
            Some(
                RegexBuilder::new(&pattern)
                    .case_insensitive(!f.case)
                    .unicode(!f.ascii)
                    .size_limit(12 * 1024 * 1024)
                    .build()
                    .map_err(|e| tr!(RegexInvalid, e))?,
            )
        } else {
            None
        };
        Ok(Self { f, literal, rx })
    }
    #[inline]
    pub fn yes(&self, s: &str) -> bool {
        let f = &self.f;
        if self.rx.is_none() && !f.no_punct && !f.no_space && s.is_ascii() {
            let a = s.as_bytes();
            let b = self.literal.as_bytes();
            if b.len() > a.len() {
                return false;
            }
            if f.whole {
                return if f.case { a == b } else { a.eq_ignore_ascii_case(b) };
            }
            if f.prefix {
                return if f.case { a.starts_with(b) } else { a[..b.len()].eq_ignore_ascii_case(b) };
            }
            if f.suffix {
                return if f.case { a.ends_with(b) } else { a[a.len() - b.len()..].eq_ignore_ascii_case(b) };
            }
            if b.is_empty() {
                return true;
            }
            if f.case {
                return s.contains(&self.literal);
            }
            let hi = b[0].to_ascii_uppercase();
            return memchr::memchr2_iter(b[0], hi, &a[..=a.len() - b.len()])
                .any(|i| a[i..i + b.len()].eq_ignore_ascii_case(b));
        }
        let t = if f.regex { Cow::Borrowed(s) } else { Cow::Owned(fold(s, f)) };
        if let Some(rx) = &self.rx {
            rx.is_match(&t)
        } else if f.whole {
            t == self.literal
        } else if f.prefix {
            t.starts_with(&self.literal)
        } else if f.suffix {
            t.ends_with(&self.literal)
        } else {
            t.contains(&self.literal)
        }
    }
}
pub fn expand(s: &str) -> String {
    let mut s = s.to_owned();
    for (k, v) in [("quot:", "\""), ("apos:", "'"), ("lt:", "<"), ("gt:", ">"), ("amp:", "&")] {
        s = s.replace(&format!("&{k}"), v)
    }
    s.replace('\0', ":")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize() {
        for (pat, s, b) in [
            ("报告", "项目报告.pdf", true),
            ("Résumé", "re\u{301}sume\u{301}.PDF", true),
            ("ss", "Straße", true),
            ("?.jpg", "中.JPG", true),
            ("?.jpg", "中国.jpg", false),
            ("*.pdf", "index.PDF.bak", false),
            ("a", "", false),
            ("", "A", true),
        ] {
            assert_eq!(Text::new(pat, Flags::default()).unwrap().yes(s), b, "{pat} {s}")
        }
        assert!(!Text::new("resume", Flags { accents: true, ..Default::default() }).unwrap().yes("résumé"));
        assert!(
            Text::new("résumé", Flags { accents: true, ..Default::default() }).unwrap().yes("re\u{301}sume\u{301}")
        );
    }
}
