//! A calendar by link (.ics, as Google or Outlook give it): the events of the next 45 days, repeats included.
//! Platform independent: the platform downloads the text and says how a UTC time looks on the local clock.

use crate::calendar::{civil_from_days, days_from_civil, stamp, valid_date, weekday_of_day, Mins};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IcsEvent {
    /// local time
    pub t: Mins,
    pub name: String,
    pub all_day: bool,
}

const DAYS_AHEAD: i64 = 45;
const MAX_EVENTS: usize = 300;

/// `webcal://` and `https://` links, split into the host and the path. Anything else is refused.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("webcal://") {
        &url[9..]
    } else {
        return None;
    };
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(cut);
    let ok = !host.is_empty() && host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    if !ok || path.chars().any(|c| c.is_control() || c == ' ') {
        return None;
    }
    let path = path.split('#').next().unwrap_or("");
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    Some((host.to_string(), path))
}

fn number(s: &str, from: usize, to: usize) -> Option<i64> {
    let part = s.get(from..to)?;
    part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok()).flatten()
}

/// `20261224`, `20261224T153000` (local, or of a named zone taken as local) or `20261224T123000Z`.
fn date(v: &str, to_local: &dyn Fn(Mins) -> Mins) -> Option<(Mins, bool)> {
    let v = v.trim();
    let (y, m, d) = (number(v, 0, 4)?, number(v, 4, 6)?, number(v, 6, 8)?);
    if !valid_date(y, m, d) {
        return None;
    }
    if v.len() == 8 {
        return Some((stamp(y, m, d, 0, 0), true));
    }
    if v.get(8..9) != Some("T") {
        return None;
    }
    let (h, min) = (number(v, 9, 11)?, number(v, 11, 13)?);
    number(v, 13, 15)?;
    if h > 23 || min > 59 {
        return None;
    }
    let t = stamp(y, m, d, h, min);
    match v.get(15..) {
        Some("") => Some((t, false)),
        Some("Z") => Some((to_local(t), false)),
        _ => None,
    }
}

fn text_value(v: &str) -> String {
    let mut out = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(if c.is_control() { ' ' } else { c });
        }
    }
    out.trim().chars().take(160).collect()
}

/// The same day and time `n` months later; a day that the month does not have becomes its last one.
fn add_months(t: Mins, n: i64) -> Mins {
    let day = t.div_euclid(1440);
    let (y, m, d) = civil_from_days(day);
    let all = y * 12 + (m - 1) + n;
    let (y, m) = (all.div_euclid(12), all.rem_euclid(12) + 1);
    let d = (28..=d).rev().find(|d| valid_date(y, m, *d)).unwrap_or(d);
    days_from_civil(y, m, d) * 1440 + t.rem_euclid(1440)
}

#[derive(Default)]
struct Raw {
    name: String,
    start: Option<(Mins, bool)>,
    rule: String,
    except: Vec<Mins>,
}

/// The starts of an event that fall into the window of days.
fn occurrences(e: &Raw, start: Mins, from: i64, to: i64, to_local: &dyn Fn(Mins) -> Mins) -> Vec<Mins> {
    let inside = |t: Mins| (from..=to).contains(&t.div_euclid(1440));
    if e.rule.is_empty() {
        return if inside(start) { vec![start] } else { Vec::new() };
    }
    let part = |key: &str| {
        e.rule.split(';').find_map(|kv| kv.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.to_string()))
    };
    let freq = part("FREQ").unwrap_or_default().to_ascii_uppercase();
    let step: i64 = part("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 1000);
    let count: i64 = part("COUNT").and_then(|v| v.parse().ok()).unwrap_or(100_000);
    // the last day of the repeat, all of it
    let until = part("UNTIL").and_then(|v| date(&v, to_local)).map(|(t, _)| t + 1440).unwrap_or(Mins::MAX);
    // 0 = Sunday, as in the calendar module
    let by: Vec<i64> = part("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|d| {
                    let d: String = d.chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase();
                    ["SU", "MO", "TU", "WE", "TH", "FR", "SA"].iter().position(|x| *x == d).map(|p| p as i64)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::new();
    let (first_day, time) = (start.div_euclid(1440), start.rem_euclid(1440));
    let mut n = 0;
    if freq == "WEEKLY" && !by.is_empty() {
        let week0 = first_day - weekday_of_day(first_day);
        // a repeat that began long ago: jump close to the window (not possible when the number of times is limited)
        let mut day = if part("COUNT").is_none() { first_day.max(from - 7) } else { first_day };
        let mut guard = 0;
        while day <= to && day * 1440 + time < until && n < count && guard < 4000 {
            guard += 1;
            if ((day - week0) / 7) % step == 0 && by.contains(&weekday_of_day(day)) {
                n += 1;
                if day >= from {
                    out.push(day * 1440 + time);
                }
            }
            day += 1;
        }
        return out;
    }
    let every = match freq.as_str() {
        "DAILY" => Some(step * 1440),
        "WEEKLY" => Some(step * 7 * 1440),
        "MONTHLY" | "YEARLY" => None,
        _ => return if inside(start) { vec![start] } else { Vec::new() },
    };
    let months = if freq == "YEARLY" { 12 * step } else { step };
    let at = |i: i64| match every {
        Some(e) => start + i * e,
        None => add_months(start, i * months),
    };
    let mut i = match every {
        Some(e) if from * 1440 > start => (from * 1440 - start) / e,
        _ => 0,
    };
    let mut guard = 0;
    while i < count && guard < 4000 {
        guard += 1;
        let t = at(i);
        if t.div_euclid(1440) > to || t >= until {
            break;
        }
        if t.div_euclid(1440) >= from {
            out.push(t);
        }
        i += 1;
    }
    out
}

/// The events from yesterday to 45 days ahead, the nearest first. `today` = days since 1970 on the local clock.
pub fn parse(text: &str, today: i64, to_local: &dyn Fn(Mins) -> Mins) -> Vec<IcsEvent> {
    // long lines are folded: a line that starts with a space or a tab goes on the previous one
    let mut lines: Vec<String> = Vec::new();
    for l in text.lines() {
        match l.strip_prefix([' ', '\t']) {
            Some(rest) if !lines.is_empty() => lines.last_mut().unwrap().push_str(rest),
            _ => lines.push(l.to_string()),
        }
    }
    let (from, to) = (today - 1, today + DAYS_AHEAD);
    let mut out = Vec::new();
    let mut event: Option<Raw> = None;
    // an alarm inside an event has lines of its own, they are skipped
    let mut inner = 0;
    for l in &lines {
        let l = l.trim_end();
        if l.eq_ignore_ascii_case("BEGIN:VEVENT") {
            event = Some(Raw::default());
            inner = 0;
            continue;
        }
        let Some(e) = event.as_mut() else { continue };
        if l.starts_with("BEGIN:") {
            inner += 1;
        } else if l.eq_ignore_ascii_case("END:VEVENT") {
            if let (Some((start, all_day)), false) = (e.start, e.name.is_empty()) {
                for t in occurrences(e, start, from, to, to_local) {
                    if !e.except.contains(&t) {
                        out.push(IcsEvent { t, name: e.name.clone(), all_day });
                    }
                }
            }
            event = None;
        } else if l.starts_with("END:") {
            inner -= 1;
        } else if inner == 0 {
            let Some((head, value)) = l.split_once(':') else { continue };
            match head.split(';').next().unwrap_or("") {
                "SUMMARY" => e.name = text_value(value),
                "DTSTART" => e.start = date(value, to_local),
                "RRULE" => e.rule = value.trim().to_string(),
                "EXDATE" => e.except.extend(value.split(',').filter_map(|v| date(v, to_local)).map(|d| d.0)),
                _ => {}
            }
        }
        if out.len() > 5000 {
            break;
        }
    }
    out.sort();
    out.dedup();
    out.truncate(MAX_EVENTS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::to_text;

    fn run(body: &str) -> Vec<(String, String, bool)> {
        let today = days_from_civil(2026, 12, 23);
        let text = format!("BEGIN:VCALENDAR\r\n{body}END:VCALENDAR\r\n");
        // the local clock is three hours ahead of UTC
        parse(&text, today, &|t| t + 180).into_iter().map(|e| (to_text(e.t), e.name, e.all_day)).collect()
    }

    fn ev(lines: &str) -> String {
        format!("BEGIN:VEVENT\r\n{lines}END:VEVENT\r\n")
    }

    #[test]
    fn single_events_utc_whole_days_folded_lines_and_the_window() {
        let body = ev("SUMMARY:Созвон\\, важный\r\n  очень\r\nDTSTART:20261224T123000Z\r\nBEGIN:VALARM\r\nSUMMARY:чужое\r\nEND:VALARM\r\n")
            + &ev("SUMMARY:Праздник\r\nDTSTART;VALUE=DATE:20261231\r\n")
            + &ev("SUMMARY:Давно\r\nDTSTART:20260101T100000\r\n")
            + &ev("SUMMARY:Не скоро\r\nDTSTART:20270601T100000\r\n")
            + &ev("SUMMARY:Битое\r\nDTSTART:2026-12-24\r\n");
        assert_eq!(run(&body), vec![("2026-12-24T15:30".into(), "Созвон, важный очень".into(), false), ("2026-12-31T00:00".into(), "Праздник".into(), true)]);
    }

    #[test]
    fn repeats_by_week_month_and_year_with_limits_and_exceptions() {
        // Mondays and Fridays every week since long ago, one Monday cancelled
        let body = ev("SUMMARY:Зал\r\nDTSTART;TZID=Europe/Moscow:20240101T190000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20270105T000000\r\nEXDATE;TZID=Europe/Moscow:20261228T190000\r\n");
        let got: Vec<String> = run(&body).into_iter().map(|e| e.0).collect();
        assert_eq!(got, ["2026-12-25T19:00", "2027-01-01T19:00", "2027-01-04T19:00"]);
        // the 31st: a short month takes its last day
        let body = ev("SUMMARY:Отчёт\r\nDTSTART:20261031T090000\r\nRRULE:FREQ=MONTHLY\r\n");
        let got: Vec<String> = run(&body).into_iter().map(|e| e.0).collect();
        assert_eq!(got, ["2026-12-31T09:00", "2027-01-31T09:00"]);
        let body = ev("SUMMARY:День рождения\r\nDTSTART;VALUE=DATE:19900105\r\nRRULE:FREQ=YEARLY\r\n");
        assert_eq!(run(&body), vec![("2027-01-05T00:00".into(), "День рождения".into(), true)]);
        // a limited number of times that ran out long ago
        let body = ev("SUMMARY:Курс\r\nDTSTART:20250101T100000\r\nRRULE:FREQ=DAILY;COUNT=10\r\n");
        assert!(run(&body).is_empty());
        let body = ev("SUMMARY:Таблетки\r\nDTSTART:20261220T080000\r\nRRULE:FREQ=DAILY;INTERVAL=2;COUNT=5\r\n");
        let got: Vec<String> = run(&body).into_iter().map(|e| e.0).collect();
        assert_eq!(got, ["2026-12-22T08:00", "2026-12-24T08:00", "2026-12-26T08:00", "2026-12-28T08:00"]);
    }

    #[test]
    fn only_safe_links() {
        assert_eq!(split_url(" webcal://p01.icloud.com/x/y.ics "), Some(("p01.icloud.com".into(), "/x/y.ics".into())));
        assert_eq!(split_url("https://calendar.google.com/a%40b/basic.ics?x=1#f"), Some(("calendar.google.com".into(), "/a%40b/basic.ics?x=1".into())));
        for bad in ["http://a.com/x.ics", "file:///c:/x", "https://user@host/x", "https://host:8080/x", "https:///x", "ссылка"] {
            assert_eq!(split_url(bad), None, "{bad}");
        }
    }
}
