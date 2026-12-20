//! Dates for the "Дела" tab: a moment is a number of minutes since 1970-01-01 00:00 of the LOCAL time (no time zones, no
//! libraries), the phrase parser ("завтра 15:30 Созвон", "через 20 мин чай", "в пятницу в 19 кино", "25.11 12:00 врач")
//! and the words shown to the user ("Сегодня", "Через 12 мин"). The rules are those of the PowerShell island.

/// Minutes since 1970-01-01 00:00 local time.
pub type Mins = i64;

/// The local time now: minutes and the seconds on top (for "Через 4 мин" to round down like the old island).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub mins: Mins,
    pub secs: u8,
}

impl Now {
    pub fn new(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Now {
        Now { mins: stamp(year, month, day, hour, minute), secs: second.clamp(0, 59) as u8 }
    }
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

pub fn valid_date(y: i64, m: i64, d: i64) -> bool {
    (1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

pub fn stamp(y: i64, m: i64, d: i64, hh: i64, mm: i64) -> Mins {
    days_from_civil(y, m, d) * 1440 + hh * 60 + mm
}

/// year, month, day, hour, minute
pub fn parts(t: Mins) -> (i64, i64, i64, i64, i64) {
    let days = t.div_euclid(1440);
    let rest = t.rem_euclid(1440);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rest / 60, rest % 60)
}

/// 0 = Sunday
pub fn weekday_of_day(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

fn day_of(t: Mins) -> i64 {
    t.div_euclid(1440)
}

/// "2026-12-17T15:30", the way events are kept in the file.
pub fn to_text(t: Mins) -> String {
    let (y, m, d, hh, mm) = parts(t);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", y, m, d, hh, mm)
}

pub fn from_text(s: &str) -> Option<Mins> {
    let s = s.trim();
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, dd) = (d.next()?.parse::<i64>().ok()?, d.next()?.parse::<i64>().ok()?, d.next()?.parse::<i64>().ok()?);
    let mut t = time.split(':');
    let (hh, mm) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    if !valid_date(y, m, dd) || !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return None;
    }
    Some(stamp(y, m, dd, hh, mm))
}

// ------------------------------------------------------------------------------------------------ the phrase parser

fn is_unit_min(w: &str) -> bool {
    w == "м" || (w.starts_with("мин") && w.chars().all(|c| c.is_alphanumeric()))
}

fn is_unit_hour(w: &str) -> bool {
    w == "ч" || (w.starts_with("час") && w.chars().all(|c| c.is_alphanumeric()))
}

fn weekday_word(w: &str) -> Option<i64> {
    Some(match w {
        "понедельник" | "пн" => 1,
        "вторник" | "вт" => 2,
        "среда" | "среду" | "ср" => 3,
        "четверг" | "чт" => 4,
        "пятница" | "пятницу" | "пт" => 5,
        "суббота" | "субботу" | "сб" => 6,
        "воскресенье" | "вс" => 0,
        _ => return None,
    })
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// A word "15:30": hours and minutes as written (not checked).
fn clock_word(w: &str) -> Option<(i64, i64)> {
    let (h, m) = w.split_once(':')?;
    if digits(h) && h.len() <= 2 && digits(m) && m.len() == 2 {
        Some((h.parse().ok()?, m.parse().ok()?))
    } else {
        None
    }
}

/// A word "25.11" or "25.11.2026": day, month, year (if written).
fn date_word(w: &str) -> Option<(i64, i64, Option<i64>)> {
    let mut it = w.split('.');
    let (d, m) = (it.next()?, it.next()?);
    let y = it.next();
    if it.next().is_some() || !digits(d) || d.len() > 2 || !digits(m) || m.len() > 2 {
        return None;
    }
    let y = match y {
        Some(y) if digits(y) && (2..=4).contains(&y.len()) => Some(y.parse().ok()?),
        Some(_) => return None,
        None => None,
    };
    Some((d.parse().ok()?, m.parse().ok()?, y))
}

/// "завтра 15:30 Созвон" -> (the moment, "Созвон"). `None` when the phrase has no date or time in it.
pub fn parse_event(text: &str, now: Mins) -> Option<(Mins, String)> {
    let orig: Vec<&str> = text.split_whitespace().collect();
    // a comma or a colon stuck to a word ("завтра: встреча", "в 15:30, созвон") does not hide it
    let low: Vec<String> = orig.iter().map(|w| w.trim_end_matches([',', ';', ':']).to_lowercase()).collect();
    let mut cut = vec![false; orig.len()];
    let name_of = |cut: &[bool]| -> String { orig.iter().zip(cut).filter(|(_, c)| !**c).map(|(w, _)| *w).collect::<Vec<_>>().join(" ") };
    let clean = |s: String| -> String { s.trim_start_matches(|c: char| c.is_whitespace() || ",.:;-–—".contains(c)).trim().to_string() };
    let today = day_of(now);

    // relative: "через 20 мин", "через 2 часа", "через 20мин"
    for i in 0..low.len() {
        if low[i] != "через" || i + 1 >= low.len() {
            continue;
        }
        let w = &low[i + 1];
        let nd = w.chars().take_while(|c| c.is_ascii_digit()).count();
        if nd == 0 || nd > 3 {
            continue;
        }
        let n: i64 = w[..nd].parse().ok()?;
        let rest = &w[nd..];
        let (unit, used) = if !rest.is_empty() {
            (rest.to_string(), 2)
        } else if i + 2 < low.len() {
            (low[i + 2].clone(), 3)
        } else {
            continue;
        };
        let t = if is_unit_hour(&unit) {
            now + n * 60
        } else if is_unit_min(&unit) {
            now + n
        } else {
            continue;
        };
        for c in cut.iter_mut().skip(i).take(used) {
            *c = true;
        }
        let name = clean(name_of(&cut));
        let name = if name.is_empty() { "Напоминание".to_string() } else { name };
        return Some((t, name));
    }

    let mut date: Option<i64> = None; // a day number
    let mut wd: i64 = -1;
    let (mut h, mut mi) = (-1i64, 0i64);

    if let Some(i) = low.iter().position(|w| matches!(w.as_str(), "сегодня" | "завтра" | "послезавтра")) {
        date = Some(today + match low[i].as_str() { "сегодня" => 0, "завтра" => 1, _ => 2 });
        cut[i] = true;
    }
    if date.is_none() {
        if let Some(i) = low.iter().position(|w| date_word(w).is_some()) {
            let (dd, mo, yy) = date_word(&low[i]).unwrap();
            let (cy, _, _) = civil_from_days(today);
            let explicit = yy.is_some();
            let year = match yy {
                Some(y) if y < 100 => y + 2000,
                Some(y) => y,
                None => cy,
            };
            if valid_date(year, mo, dd) {
                let mut cand = days_from_civil(year, mo, dd);
                if !explicit && cand < today {
                    // the next year that has this day (29 February!)
                    let mut y2 = year + 1;
                    while !valid_date(y2, mo, dd) && y2 < year + 9 {
                        y2 += 1;
                    }
                    cand = days_from_civil(y2, mo, dd);
                }
                date = Some(cand);
                cut[i] = true;
            }
        }
    }
    if date.is_none() {
        if let Some(i) = low.iter().position(|w| weekday_word(w).is_some()) {
            wd = weekday_word(&low[i]).unwrap();
            cut[i] = true;
            if i > 0 && (low[i - 1] == "в" || low[i - 1] == "во") {
                cut[i - 1] = true;
            }
        }
    }
    // time: "15:30" / "в 15:30" / "в 18" / "в 18 часов"
    if let Some(i) = low.iter().position(|w| clock_word(w).is_some()) {
        let (hh, mm) = clock_word(&low[i]).unwrap();
        if hh <= 23 && mm <= 59 {
            h = hh;
            mi = mm;
            cut[i] = true;
            if i > 0 && low[i - 1] == "в" {
                cut[i - 1] = true;
            }
        }
    } else {
        for i in 0..low.len() {
            if low[i] != "в" || i + 1 >= low.len() {
                continue;
            }
            let w = &low[i + 1];
            let nd = w.chars().take_while(|c| c.is_ascii_digit()).count();
            if nd == 0 || nd > 2 {
                continue;
            }
            let rest = &w[nd..];
            let mut used = 2;
            if rest.is_empty() {
                if i + 2 < low.len() && is_unit_hour(&low[i + 2]) {
                    used = 3;
                }
            } else if !is_unit_hour(rest) {
                continue;
            }
            let hh: i64 = w[..nd].parse().ok()?;
            if hh <= 23 {
                h = hh;
                mi = 0;
                for c in cut.iter_mut().skip(i).take(used) {
                    *c = true;
                }
            }
            break;
        }
    }
    if date.is_none() && wd < 0 && h < 0 {
        return None;
    }
    let name = clean(name_of(&cut));
    let name = if name.is_empty() { "Событие".to_string() } else { name };
    let name: String = name.chars().take(120).collect();
    let (hh, mm) = if h < 0 { (9, 0) } else { (h, mi) };
    let at = |day: i64| day * 1440 + hh * 60 + mm;
    let day = if wd >= 0 {
        let delta = (wd - weekday_of_day(today) + 7) % 7;
        let mut d = today + delta;
        if delta == 0 && at(d) <= now {
            d += 7;
        }
        d
    } else if let Some(d) = date {
        d
    } else if at(today) <= now {
        today + 1
    } else {
        today
    };
    Some((at(day), name))
}

// ------------------------------------------------------------------------------------------------ words

const WEEKDAYS: [&str; 7] = ["Воскресенье", "Понедельник", "Вторник", "Среда", "Четверг", "Пятница", "Суббота"];
const MONTHS: [&str; 12] = ["янв", "февр", "мар", "апр", "мая", "июн", "июл", "авг", "сент", "окт", "нояб", "дек"];

/// "Сегодня", "Завтра", "Послезавтра", a weekday within a week, otherwise "5 янв".
pub fn fmt_day(t: Mins, now: Mins) -> String {
    let d = day_of(t);
    let diff = d - day_of(now);
    match diff {
        0 => "Сегодня".to_string(),
        1 => "Завтра".to_string(),
        2 => "Послезавтра".to_string(),
        3..=6 => WEEKDAYS[weekday_of_day(d) as usize].to_string(),
        _ => {
            let (_, m, dd) = civil_from_days(d);
            format!("{} {}", dd, MONTHS[(m - 1) as usize])
        }
    }
}

pub fn hhmm(t: Mins) -> String {
    let (_, _, _, h, m) = parts(t);
    format!("{:02}:{:02}", h, m)
}

/// "Завтра · 15:30"
pub fn fmt_when(t: Mins, now: Mins) -> String {
    format!("{} · {}", fmt_day(t, now), hhmm(t))
}

/// The row of the list: "Завтра 15:30".
pub fn fmt_short(t: Mins, now: Mins) -> String {
    format!("{} {}", fmt_day(t, now), hhmm(t))
}

/// Whole minutes to the event, rounded down (the seconds of "now" count).
pub fn mins_left(t: Mins, now: Now) -> i64 {
    let secs = (t - now.mins) * 60 - now.secs as i64;
    secs.div_euclid(60)
}

/// "Через 12 мин", "Через 2 ч 5 мин", "Идёт сейчас"
pub fn fmt_in(t: Mins, now: Now) -> String {
    let mins = mins_left(t, now);
    if mins < 0 {
        return "Идёт сейчас".to_string();
    }
    if mins < 1 {
        return "Сейчас".to_string();
    }
    if mins < 60 {
        return format!("Через {} мин", mins);
    }
    if mins < 1440 {
        let (h, r) = (mins / 60, mins % 60);
        return if r == 0 { format!("Через {} ч", h) } else { format!("Через {} ч {} мин", h, r) };
    }
    format!("Через {} дн.", mins / 1440)
}

/// An event is "coming" until half an hour after it started.
pub fn upcoming(t: Mins, now: Mins) -> bool {
    t >= now - 30
}

#[cfg(test)]
mod tests {
    use super::*;

    // Wednesday 16 December 2026, 21:07
    fn now() -> Mins {
        stamp(2026, 12, 16, 21, 7)
    }
    fn p(s: &str) -> Option<(String, String)> {
        parse_event(s, now()).map(|(t, n)| (to_text(t), n))
    }
    fn some(t: &str, n: &str) -> Option<(String, String)> {
        Some((t.to_string(), n.to_string()))
    }

    #[test]
    fn days_and_weekdays() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 20)), (2026, 12, 20));
        assert_eq!(weekday_of_day(days_from_civil(2026, 12, 20)), 0);
        assert_eq!(weekday_of_day(days_from_civil(2026, 12, 16)), 3);
        assert_eq!(parts(stamp(2028, 2, 29, 23, 59)), (2028, 2, 29, 23, 59));
        assert_eq!(from_text("2026-12-17T15:30").map(to_text).as_deref(), Some("2026-12-17T15:30"));
        assert!(from_text("2026-02-30T10:00").is_none());
    }

    #[test]
    fn phrases_like_the_old_island() {
        assert_eq!(p("завтра 15:30 Созвон"), some("2026-12-17T15:30", "Созвон"));
        assert_eq!(p("Завтра в 15:30 Созвон с командой"), some("2026-12-17T15:30", "Созвон с командой"));
        assert_eq!(p("через 20 мин чай"), some("2026-12-16T21:27", "чай"));
        assert_eq!(p("через 20мин чай"), some("2026-12-16T21:27", "чай"));
        assert_eq!(p("чай через 2 часа"), some("2026-12-16T23:07", "чай"));
        assert_eq!(p("через 3 ч"), some("2026-12-17T00:07", "Напоминание"));
        assert_eq!(p("в пятницу в 19 кино"), some("2026-12-18T19:00", "кино"));
        assert_eq!(p("пт 19:00 кино"), some("2026-12-18T19:00", "кино"));
        assert_eq!(p("25.12 12:00 врач"), some("2026-12-25T12:00", "врач"));
        assert_eq!(p("01.01 праздник"), some("2027-01-01T09:00", "праздник"));
        assert_eq!(p("5.11.27 отпуск"), some("2027-11-05T09:00", "отпуск"));
        assert_eq!(p("послезавтра в 8 зарядка"), some("2026-12-18T08:00", "зарядка"));
        assert_eq!(p("в 18 часов ужин"), some("2026-12-17T18:00", "ужин"));
        assert_eq!(p("в 23 ч сон"), some("2026-12-16T23:00", "сон"));
        assert_eq!(p("сегодня 23:00 сон"), some("2026-12-16T23:00", "сон"));
        assert_eq!(p("завтра"), some("2026-12-17T09:00", "Событие"));
        assert_eq!(p("завтра: встреча"), some("2026-12-17T09:00", "встреча"));
    }

    #[test]
    fn weekdays_never_point_to_the_past() {
        // it is Wednesday evening: "в среду" is next Wednesday, "во вторник" is in six days
        assert_eq!(p("в среду врач"), some("2026-12-23T09:00", "врач"));
        assert_eq!(p("во вторник врач"), some("2026-12-22T09:00", "врач"));
        assert_eq!(p("в среду 22:00 врач"), some("2026-12-16T22:00", "врач"));
    }

    #[test]
    fn phrases_without_a_time_are_not_events() {
        assert_eq!(p("привет"), None);
        assert_eq!(p("купить хлеб"), None);
        assert_eq!(p("31.02 что-то"), None);
        assert_eq!(p("в 25 часов"), None);
        assert_eq!(p("   "), None);
        // a word that only looks like a number of minutes
        assert_eq!(p("через 5 яблок"), None);
    }

    #[test]
    fn long_names_are_cut() {
        let long = format!("завтра 10:00 {}", "а".repeat(300));
        assert_eq!(parse_event(&long, now()).map(|(_, n)| n.chars().count()), Some(120));
    }

    #[test]
    fn words_for_the_day_and_the_wait() {
        let n = now();
        assert_eq!(fmt_day(stamp(2026, 12, 16, 8, 0), n), "Сегодня");
        assert_eq!(fmt_day(stamp(2026, 12, 17, 8, 0), n), "Завтра");
        assert_eq!(fmt_day(stamp(2026, 12, 18, 8, 0), n), "Послезавтра");
        assert_eq!(fmt_day(stamp(2026, 12, 20, 8, 0), n), "Воскресенье");
        assert_eq!(fmt_day(stamp(2026, 12, 23, 8, 0), n), "23 дек");
        assert_eq!(fmt_day(stamp(2027, 5, 9, 8, 0), n), "9 мая");
        assert_eq!(fmt_when(stamp(2026, 12, 17, 9, 5), n), "Завтра · 09:05");
        assert_eq!(fmt_short(stamp(2026, 12, 17, 9, 5), n), "Завтра 09:05");
        let now = Now { mins: n, secs: 30 };
        assert_eq!(fmt_in(stamp(2026, 12, 16, 21, 12), now), "Через 4 мин");
        assert_eq!(fmt_in(stamp(2026, 12, 16, 21, 7), now), "Идёт сейчас");
        assert_eq!(fmt_in(stamp(2026, 12, 16, 21, 8), now), "Сейчас");
        assert_eq!(fmt_in(stamp(2026, 12, 16, 23, 7), Now { mins: n, secs: 0 }), "Через 2 ч");
        assert_eq!(fmt_in(stamp(2026, 12, 16, 23, 37), Now { mins: n, secs: 0 }), "Через 2 ч 30 мин");
        assert_eq!(fmt_in(stamp(2026, 12, 19, 21, 7), Now { mins: n, secs: 0 }), "Через 3 дн.");
        assert!(upcoming(stamp(2026, 12, 16, 20, 40), n));
        assert!(!upcoming(stamp(2026, 12, 16, 20, 36), n));
    }
}
