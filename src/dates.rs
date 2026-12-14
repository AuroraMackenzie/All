use all_locale::tr;
use chrono::{Datelike, Duration, Months, NaiveDate as Day, NaiveDateTime as Date, Timelike};
pub type Span = (i64, i64);
const MIN: i64 = i64::MIN;
const MAX: i64 = i64::MAX;

pub fn local(t: i64) -> Option<Date> {
    let mut o: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut o) }.is_null() {
        return None;
    }
    Day::from_ymd_opt(o.tm_year + 1900, (o.tm_mon + 1) as u32, o.tm_mday as u32)?.and_hms_opt(
        o.tm_hour as u32,
        o.tm_min as u32,
        o.tm_sec as u32,
    )
}
pub fn timestamp(t: Date) -> i64 {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = t.year() - 1900;
    tm.tm_mon = t.month0() as i32;
    tm.tm_mday = t.day() as i32;
    tm.tm_hour = t.hour() as i32;
    tm.tm_min = t.minute() as i32;
    tm.tm_sec = t.second() as i32;
    tm.tm_isdst = -1;
    unsafe { libc::mktime(&mut tm) }
}
pub fn format(t: i64) -> String {
    if t <= 0 {
        return "—".into();
    }
    use all_locale::Language::*;
    let mask = match all_locale::Language::current() {
        English => "%m/%d/%Y %H:%M",
        Italian | French | Spanish | Portuguese => "%d/%m/%Y %H:%M",
        German => "%d.%m.%Y %H:%M",
        Japanese | Traditional => "%Y/%m/%d %H:%M",
        Korean => "%Y. %m. %d. %H:%M",
        Simplified => "%Y-%m-%d %H:%M",
    };
    local(t).map(|d| d.format(mask).to_string()).unwrap_or_default()
}
pub fn format_bytes(n: u64) -> String {
    let suffix = if all_locale::Language::current() == all_locale::Language::French { "o" } else { "B" };
    format!("{n} {suffix}")
}
pub fn size(n: u64) -> String {
    if n < 1024 {
        return format_bytes(n);
    }
    let k = ((63 - n.leading_zeros()) / 10).min(6);
    use all_locale::Language::*;
    let language = all_locale::Language::current();
    let suffix = if language == French {
        ["o", "Ko", "Mo", "Go", "To", "Po", "Eo"]
    } else {
        ["B", "KB", "MB", "GB", "TB", "PB", "EB"]
    };
    let mut amount = format!("{:.1} {}", n as f64 / (1u64 << (k * 10)) as f64, suffix[k as usize]);
    if matches!(language, Spanish | Italian | French | German | Portuguese)
        && let Some(dot) = amount.find('.')
    {
        amount.replace_range(dot..dot + 1, ",")
    }
    amount
}
pub fn parse_time(s: &str) -> Option<i64> {
    let t = s.trim();
    if let Ok(n) = t.parse::<i64>() {
        return if n > 100000000000 { Some(n / 10_000_000 - 11644473600) } else { Some(n) };
    }
    if let Ok(v) = chrono::DateTime::parse_from_rfc3339(t) {
        return Some(v.timestamp());
    }
    if let Ok(d) = Date::parse_from_str(&t.replace('T', " "), "%Y-%m-%d %H:%M:%S%.f") {
        return Some(timestamp(d));
    }
    Day::parse_from_str(t, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(timestamp)
}
pub fn span(s: &str, one: impl Fn(&str) -> Option<Span>) -> Result<Span, String> {
    let s = s.trim();
    let bound = |s: &str| one(s.trim()).ok_or_else(|| tr!(InvalidValue, s));
    let mut out = None;
    for sep in ["..", "–", "至"] {
        if let Some((a, b)) = s.split_once(sep) {
            out = Some((if a.is_empty() { MIN } else { bound(a)?.0 }, if b.is_empty() { MAX } else { bound(b)?.1 }));
            break;
        }
    }
    if out.is_none() {
        let op = ["<=", ">=", "<", ">", "="].into_iter().find(|op| s.starts_with(op)).unwrap_or("");
        let (a, b) = bound(&s[op.len()..])?;
        out = Some(match op {
            "<=" => (MIN, b),
            ">=" => (a, MAX),
            "<" => (MIN, a.saturating_sub(1)),
            ">" => (b.saturating_add(1), MAX),
            _ => (a, b),
        });
    }
    let (a, b) = out.unwrap();
    if b < a { Err(tr!(InvertedRange).into()) } else { Ok((a, b)) }
}
pub fn number(s: &str) -> Option<Span> {
    let n = s.parse().ok()?;
    Some((n, n))
}
pub fn bytes(s: &str) -> Option<Span> {
    let s = s.trim().to_lowercase().replace([',', ' '], "");
    match s.as_str() {
        "empty" | "zero" => return Some((0, 0)),
        "tiny" => return Some((1, 16 * 1024)),
        "small" => return Some((16 * 1024 + 1, 1024 * 1024)),
        "medium" => return Some((1024 * 1024 + 1, 128 * 1024 * 1024)),
        "large" => return Some((128 * 1024 * 1024 + 1, 1024 * 1024 * 1024)),
        "huge" => return Some((1024 * 1024 * 1024 + 1, 4 * 1024 * 1024 * 1024)),
        "gigantic" => return Some((4 * 1024 * 1024 * 1024 + 1, MAX)),
        _ => {}
    }
    let i = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let unit = s[i..].trim_end_matches("bytes").trim_end_matches("ib").trim_end_matches('b');
    let k = ["", "k", "m", "g", "t", "p", "e"].iter().position(|n| *n == unit)?;
    let n = s[..i].parse::<f64>().ok()? * (1u64 << (10 * k)) as f64;
    (n.is_finite() && n >= 0. && n <= MAX as f64).then_some((n.round() as i64, n.round() as i64))
}
pub fn age(s: &str) -> Option<Span> {
    let s = s.trim().to_ascii_lowercase();
    let i = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let unit = match &s[i..] {
        "s" | "sec" => 1,
        "m" | "min" => 60,
        "h" | "hour" => 3600,
        "" | "d" | "day" | "days" => 86400,
        "w" | "weeks" => 604800,
        "mo" | "months" => 2592000,
        "y" | "years" => 31536000,
        _ => return None,
    };
    let n = s[..i].parse::<i64>().ok()?.checked_mul(unit)?;
    Some((n, n))
}
pub fn date(s: &str, now: i64) -> Option<Span> {
    let trimmed = s.trim();
    if trimmed.contains(':') {
        if let Some(t) = parse_time(trimmed) {
            return Some((t, t));
        }
        if let Ok(d) = Date::parse_from_str(&trimmed.replace(['T', 't'], " "), "%Y-%m-%d %H:%M") {
            let t = timestamp(d);
            return Some((t, t.saturating_add(59)));
        }
    }
    let today = local(now)?.date();
    let mon = today.with_day(1)?;
    let wk = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let year = today.with_ordinal(1)?;
    let next = |d: Day| d.succ_opt();
    let s = s.trim().to_lowercase().replace(' ', "");
    let (d, e) = match s.as_str() {
        "today" | "今天" => (today, next(today)?),
        "yesterday" | "昨天" => (today.pred_opt()?, today),
        "thisweek" | "本周" => (wk, wk + Duration::weeks(1)),
        "lastweek" | "上周" => (wk - Duration::weeks(1), wk),
        "thismonth" | "本月" => (mon, mon + Months::new(1)),
        "lastmonth" | "上月" => (mon - Months::new(1), mon),
        "thisyear" | "今年" => (year, year + Months::new(12)),
        "lastyear" | "去年" => (year - Months::new(12), year),
        "now" => return Some((now, now)),
        _ => {
            let t = s.strip_prefix("last").or_else(|| s.strip_prefix("past")).unwrap_or(&s);
            if t.ends_with(|c: char| c.is_ascii_alphabetic())
                && let Some((n, _)) = age(t)
            {
                return Some((now.saturating_sub(n), now));
            }
            if let Ok(v) = Date::parse_from_str(&s, "%Y-%m-%dt%H:%M:%S") {
                let n = timestamp(v);
                return Some((n, n));
            }
            let t = s.replace('/', "-");
            let parts: Vec<_> = t.split('-').collect();
            if parts.len() > 3 || parts[0].len() != 4 {
                return None;
            }
            let m = parts.get(1).unwrap_or(&"1").parse().ok()?;
            let day = parts.get(2).unwrap_or(&"1").parse().ok()?;
            let d = Day::from_ymd_opt(parts[0].parse().ok()?, m, day)?;
            (
                d,
                match parts.len() {
                    1 => d.checked_add_months(Months::new(12))?,
                    2 => d.checked_add_months(Months::new(1))?,
                    _ => next(d)?,
                },
            )
        }
    };
    Some((timestamp(d.and_hms_opt(0, 0, 0)?), timestamp(e.and_hms_opt(0, 0, 0)?) - 1))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds() {
        assert_eq!(span("1.5MB..2miB", bytes).unwrap(), (1572864, 2097152));
        assert_eq!(span(">2GB", bytes).unwrap().0, 2147483649);
        assert!(span("4..3", number).is_err());
        assert!(span("1pt", bytes).is_err());
        let t = parse_time("2024-02-29T12:17:01").unwrap();
        assert_eq!(date("2024-02", t), date("thismonth", t));
        assert!(date("2025-02-29", t).is_none());
        assert_eq!(date("yesterday", t).unwrap().1 + 1, date("today", t).unwrap().0);
        assert_eq!(parse_time("116444736000000000"), Some(0));
    }
}
