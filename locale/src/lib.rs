//! UI language is a display preference. File paths, matching options,
//! saved search expressions and the on-disk index have no language ID.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    fmt::Display,
    sync::atomic::{AtomicU8, Ordering},
};

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

impl Language {
    pub fn code(self) -> &'static str {
        CODES[self as usize]
    }
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }
    pub fn text(self, key: Key) -> &'static str {
        MESSAGES[self as usize][key as usize]
    }
    pub fn parse(name: &str) -> Option<Self> {
        let tag = name.trim().to_ascii_lowercase().replace('_', "-");
        if let Some(id) = LANGUAGES.into_iter().find(|l| l.code().eq_ignore_ascii_case(&tag)) {
            return Some(id);
        }
        let base = tag.split('-').next()?;
        match base {
            "zh" if tag.split('-').any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) => Some(Self::Traditional),
            "zh" => Some(Self::Simplified),
            "pt" => Some(Self::Portuguese),
            _ => LANGUAGES.into_iter().find(|l| l.code() == base),
        }
    }
    pub fn current() -> Self {
        LANGUAGES[CURRENT.load(Ordering::Relaxed) as usize]
    }
    pub fn activate(self) {
        CURRENT.store(self as u8, Ordering::Relaxed)
    }
}
impl Serialize for Language {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}
impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::parse(&String::deserialize(d)?).unwrap_or_default())
    }
}
pub fn text(key: Key) -> &'static str {
    Language::current().text(key)
}

/// Replace only numbered slots in the original template. Values may contain
/// braces and are never reparsed, even in file paths and regex examples.
pub fn interpolate(template: &str, values: &[&dyn Display]) -> String {
    use std::fmt::Write as _;
    let mut result = String::with_capacity(template.len() + values.len() * 10);
    let mut rest = template;
    while let Some((left, right)) = rest.split_once('{') {
        result.push_str(left);
        if let Some((digits, tail)) = right.split_once('}')
            && let Ok(i) = digits.parse::<usize>()
            && let Some(v) = values.get(i)
        {
            write!(&mut result, "{v}").unwrap();
            rest = tail
        } else {
            result.push('{');
            rest = right
        }
    }
    result.push_str(rest);
    result
}

#[macro_export]
macro_rules! tr {
    ($key:ident) => { $crate::text($crate::Key::$key) };
    ($key:ident, $($arg:expr),+ $(,)?) => {{
        $crate::interpolate($crate::text($crate::Key::$key), &[$(&$arg as &dyn ::std::fmt::Display),+])
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ten_locales_round_trip() {
        assert_eq!(LANGUAGES.len(), 10);
        assert_eq!(Language::default(), Language::English);
        assert_eq!(Language::parse("zh_TW"), Some(Language::Traditional));
        assert_eq!(Language::parse("zh-Hans-CN"), Some(Language::Simplified));
        assert_eq!(Language::parse("pt"), Some(Language::Portuguese));
        assert_eq!(Language::parse("en-GB"), Some(Language::English));
        assert_eq!(Language::parse("xyz"), None);
        for lang in LANGUAGES {
            assert_eq!(Language::parse(lang.code()), Some(lang));
            assert!(!lang.name().is_empty());
            assert!(MESSAGES[lang as usize].iter().all(|s| !s.trim().is_empty()));
        }
    }
    #[test]
    fn user_text_is_opaque() {
        assert_eq!(interpolate("Use {n} for {1}, then {0}.", &[&"{1}", &"The {0}"]), "Use {n} for The {0}, then {1}.");
    }
}
