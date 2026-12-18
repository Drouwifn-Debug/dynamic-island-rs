//! Song lyrics from LRCLIB (free, no key): which words to search for, which of the found versions is the best, and the
//! parsing of the synchronised ("LRC") text. Platform independent: the network is a function that the caller gives.
//!
//! Titles and artists come in many shapes ("Artist - Song (Official Video)", "Artist - Topic", "Song feat. X"), so the
//! search cleans them, tries several spellings and picks the most COMPLETE and best matching version.

/// What the interface asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct LyrRequest {
    /// the same key comes back with the answer
    pub key: String,
    pub title: String,
    pub artist: String,
    /// length of the track in seconds, 0 = unknown
    pub dur: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyrState {
    Ok,
    /// nothing found for this song
    None,
    /// the internet did not answer
    Err,
}

#[derive(Clone, Debug)]
pub struct LyrResult {
    pub key: String,
    pub state: LyrState,
    /// the lines have times (`times` is as long as `texts`)
    pub synced: bool,
    pub times: Vec<f32>,
    pub texts: Vec<String>,
}

impl LyrResult {
    /// an answer without text
    pub fn bare(key: &str, state: LyrState) -> LyrResult {
        LyrResult { key: key.to_string(), state, synced: false, times: Vec::new(), texts: Vec::new() }
    }
}

// ---------------------------------------------------------------------------------------------- cleaning

fn lc(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Words that mark a bracket group as "not part of the title".
const BRACKET_WORDS: [&str; 26] = [
    "feat", "ft", "featuring", "remaster", "remastered", "live", "version", "edit", "remix", "official", "lyric", "lyrics", "audio", "video", "visualizer",
    "visualiser", "clip", "karaoke", "cover", "ost", "soundtrack", "hd", "4k", "из фильма", "саундтрек", "премьера",
];

/// `low` contains the word `w` (whole word: the neighbours are not letters or digits).
fn has_word(low: &[char], w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    if w.is_empty() || low.len() < w.len() {
        return false;
    }
    for i in 0..=low.len() - w.len() {
        if low[i..i + w.len()] == w[..] && (i == 0 || !is_word(low[i - 1])) && (i + w.len() == low.len() || !is_word(low[i + w.len()])) {
            return true;
        }
    }
    false
}

fn starts_with_ci(low: &[char], p: &str) -> bool {
    let p: Vec<char> = p.chars().collect();
    low.len() >= p.len() && low[..p.len()] == p[..]
}

fn collapse(chars: &[char]) -> String {
    let s: String = chars.iter().collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Song (Official Video) - Remastered 2011 feat. X" -> "Song"
pub fn clean_title(title: &str) -> String {
    let mut chars: Vec<char> = title.chars().collect();

    // 1. bracket groups that hold one of the words: ( ... ) [ ... ] { ... }
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '(' | '[' | '{') {
            if let Some(off) = chars[i + 1..].iter().position(|c| matches!(c, ')' | ']' | '}')) {
                let j = i + 1 + off;
                let inner: Vec<char> = chars[i + 1..j].iter().map(|c| lc(*c)).collect();
                if BRACKET_WORDS.iter().any(|w| has_word(&inner, w)) {
                    let mut a = i;
                    while a > 0 && chars[a - 1].is_whitespace() {
                        a -= 1;
                    }
                    chars.drain(a..=j);
                    i = a;
                    continue;
                }
            }
        }
        i += 1;
    }

    // 2. " - Remastered 2011", " – Live", " - 1999 ..." to the end
    let low: Vec<char> = chars.iter().map(|c| lc(*c)).collect();
    let mut cut: Option<usize> = None;
    for i in 0..chars.len() {
        if matches!(chars[i], '-' | '–' | '—') && i > 0 && chars[i - 1].is_whitespace() && i + 1 < chars.len() && chars[i + 1].is_whitespace() {
            let mut b = i + 1;
            while b < chars.len() && chars[b].is_whitespace() {
                b += 1;
            }
            let rest = &low[b..];
            let words = ["remaster", "live", "radio edit", "single version", "album version", "official", "lyric", "audio"];
            let year = rest.len() >= 4 && rest[..4].iter().all(|c| c.is_ascii_digit());
            if year || words.iter().any(|w| starts_with_ci(rest, w)) {
                let mut a = i;
                while a > 0 && chars[a - 1].is_whitespace() {
                    a -= 1;
                }
                cut = Some(a);
                break;
            }
        }
    }
    if let Some(a) = cut {
        chars.truncate(a);
    }

    // 3. " feat. X" / " ft X" / " featuring X" to the end
    let low: Vec<char> = chars.iter().map(|c| lc(*c)).collect();
    let mut i = 0;
    let mut cut: Option<usize> = None;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            let mut b = i;
            while b < chars.len() && chars[b].is_whitespace() {
                b += 1;
            }
            let rest = &low[b..];
            for w in ["featuring", "feat", "ft"] {
                if starts_with_ci(rest, w) {
                    let mut e = b + w.chars().count();
                    if e < chars.len() && chars[e] == '.' {
                        e += 1;
                    }
                    if e < chars.len() && chars[e].is_whitespace() {
                        cut = Some(i);
                    }
                    break;
                }
            }
            if cut.is_some() {
                break;
            }
            i = b;
        } else {
            i += 1;
        }
    }
    if let Some(a) = cut {
        chars.truncate(a);
    }
    collapse(&chars)
}

/// "The Weeknd - Topic" -> "The Weeknd"
pub fn clean_artist(artist: &str) -> String {
    let mut s: Vec<char> = artist.chars().collect();
    let trim_end = |s: &mut Vec<char>| {
        while s.last().map(|c| c.is_whitespace()).unwrap_or(false) {
            s.pop();
        }
    };
    trim_end(&mut s);
    // " - Topic"
    let low: Vec<char> = s.iter().map(|c| lc(*c)).collect();
    if low.ends_with(&['t', 'o', 'p', 'i', 'c']) {
        let mut a = s.len() - 5;
        while a > 0 && s[a - 1].is_whitespace() {
            a -= 1;
        }
        if a > 0 && matches!(s[a - 1], '-' | '–' | '—') {
            s.truncate(a - 1);
            trim_end(&mut s);
        }
    }
    let low: Vec<char> = s.iter().map(|c| lc(*c)).collect();
    if low.ends_with(&['v', 'e', 'v', 'o']) {
        s.truncate(s.len() - 4);
        trim_end(&mut s);
    }
    let low: Vec<char> = s.iter().map(|c| lc(*c)).collect();
    if low.ends_with(&['(', 'o', 'f', 'f', 'i', 'c', 'i', 'a', 'l', ')']) {
        s.truncate(s.len() - 10);
        trim_end(&mut s);
    }
    s.iter().collect::<String>().trim().to_string()
}

/// Lower case, "ё" = "е", everything that is not a letter or a digit becomes one space.
pub fn norm(s: &str) -> String {
    let mut out = String::new();
    let mut gap = true;
    for c in s.chars() {
        let c = lc(c);
        let c = if c == 'ё' { 'е' } else { c };
        if c.is_alphabetic() || c.is_numeric() {
            out.push(c);
            gap = false;
        } else if !gap {
            out.push(' ');
            gap = true;
        }
    }
    out.trim().to_string()
}

fn len(s: &str) -> usize {
    s.chars().count()
}

pub fn artist_match(want: &str, have: &str) -> bool {
    let a = norm(want);
    let b = norm(have);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    if len(&a) >= 3 && len(&b) >= 3 && (a.contains(&b) || b.contains(&a)) {
        return true;
    }
    let hb = format!(" {} ", b);
    for w in a.split(' ') {
        if len(w) >= 4 && w != "feat" && w != "with" && hb.contains(&format!(" {} ", w)) {
            return true;
        }
    }
    false
}

/// 3 = the same title, 2 = one contains the other, 0 = a different song
pub fn title_score(cand: &str, wants: &[String]) -> u32 {
    let c = norm(cand);
    if c.is_empty() {
        return 0;
    }
    let mut best = 0;
    for w in wants {
        if w.is_empty() {
            continue;
        }
        if c == *w {
            return 3;
        }
        if len(&c) >= 3 && len(w) >= 3 && (c.contains(w.as_str()) || w.contains(c.as_str())) {
            best = 2;
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------- the LRC text

/// A time stamp `[mm:ss]`, `[mm:ss.xx]`, `[mm:ss:xx]` at the start of `s`: (length in chars, seconds).
fn stamp_at(s: &[char]) -> Option<(usize, f32)> {
    if s.first() != Some(&'[') {
        return None;
    }
    let mut i = 1;
    let digits = |i: &mut usize, min: usize, max: usize| -> Option<u32> {
        let a = *i;
        let mut v = 0u32;
        while *i < s.len() && s[*i].is_ascii_digit() && *i - a < max {
            v = v * 10 + s[*i].to_digit(10).unwrap();
            *i += 1;
        }
        if *i - a >= min {
            Some(v)
        } else {
            None
        }
    };
    let m = digits(&mut i, 1, 3)?;
    if s.get(i) != Some(&':') {
        return None;
    }
    i += 1;
    let sec = digits(&mut i, 2, 2)?;
    let mut t = m as f32 * 60.0 + sec as f32;
    if matches!(s.get(i), Some('.') | Some(':')) {
        let a = i + 1;
        let mut j = a;
        while j < s.len() && s[j].is_ascii_digit() && j - a < 3 {
            j += 1;
        }
        if j > a {
            let frac: String = s[a..j].iter().collect();
            t += format!("0.{}", frac).parse::<f32>().unwrap_or(0.0);
            i = j;
        }
    }
    if s.get(i) != Some(&']') {
        return None;
    }
    Some((i + 1, t))
}

/// Time of the last stamp and how many stamps there are (to spot a version that stops half-way).
pub fn lrc_stat(lrc: &str) -> (f32, usize) {
    let mut last = 0.0f32;
    let mut n = 0;
    for line in lrc.lines() {
        let c: Vec<char> = line.chars().collect();
        for i in 0..c.len() {
            if let Some((_, t)) = stamp_at(&c[i..]) {
                last = last.max(t);
                n += 1;
            }
        }
    }
    (last, n)
}

/// The text of the line without `[..]` groups and word stamps `<mm:ss.xx>`.
fn strip_marks(c: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '[' {
            if let Some(off) = c[i..].iter().position(|x| *x == ']') {
                i += off + 1;
                continue;
            }
        }
        if c[i] == '<' {
            // <mm:ss.xx>
            let mut j = i + 1;
            let mut ok = false;
            let mut colon = false;
            while j < c.len() && (c[j].is_ascii_digit() || matches!(c[j], ':' | '.')) {
                colon |= c[j] == ':';
                j += 1;
            }
            if j < c.len() && c[j] == '>' && colon && j > i + 1 {
                ok = true;
            }
            if ok {
                i = j + 1;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out.trim().to_string()
}

/// Lines with their start times, sorted by time. Lines without text are dropped.
pub fn parse_lrc(lrc: &str) -> (Vec<f32>, Vec<String>) {
    let mut items: Vec<(f32, String)> = Vec::new();
    for line in lrc.lines() {
        let c: Vec<char> = line.chars().collect();
        // all the stamps at the start of the line: [01:02.50][02:10.00]text
        let mut stamps = Vec::new();
        let mut i = 0;
        while let Some((n, t)) = stamp_at(&c[i..]) {
            stamps.push(t);
            i += n;
        }
        if stamps.is_empty() {
            // a stamp in the middle of the line is also a stamp
            for k in 0..c.len() {
                if let Some((_, t)) = stamp_at(&c[k..]) {
                    stamps.push(t);
                }
            }
        }
        if stamps.is_empty() {
            continue;
        }
        let txt = strip_marks(&c);
        if txt.is_empty() {
            continue;
        }
        for t in stamps {
            items.push((t, txt.clone()));
        }
    }
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    items.into_iter().unzip()
}

// ---------------------------------------------------------------------------------------------- the search

fn escape(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{:02X}", b));
        }
    }
    o
}

/// Splits "A, B & C feat. D" into its first artist.
fn first_artist(a: &str) -> String {
    let c: Vec<char> = a.chars().collect();
    let low: Vec<char> = c.iter().map(|x| lc(*x)).collect();
    let mut end = c.len();
    for i in 0..c.len() {
        if matches!(c[i], ',' | ';' | '&' | '/') {
            end = i;
            break;
        }
        if c[i].is_whitespace() && i > 0 {
            let mut b = i;
            while b < c.len() && c[b].is_whitespace() {
                b += 1;
            }
            let rest = &low[b..];
            if starts_with_ci(rest, "feat") || starts_with_ci(rest, "ft") {
                end = i;
                break;
            }
        }
    }
    c[..end].iter().collect::<String>().trim().to_string()
}

/// "Artist - Song" written inside the title (typical for YouTube).
fn split_dash(t: &str) -> Option<(String, String)> {
    let c: Vec<char> = t.chars().collect();
    for i in 1..c.len().saturating_sub(1) {
        if matches!(c[i], '-' | '–' | '—' | '|') && c[i - 1].is_whitespace() && c[i + 1].is_whitespace() {
            let a: String = c[..i].iter().collect::<String>().trim().to_string();
            let b: String = c[i + 1..].iter().collect::<String>().trim().to_string();
            if !a.is_empty() && !b.is_empty() {
                return Some((a, b));
            }
        }
    }
    None
}

/// The addresses to ask (path and query), the most promising first.
pub fn queries(title: &str, artist: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut ct = clean_title(title);
    if ct.is_empty() {
        ct = title.trim().to_string();
    }
    let ca = clean_artist(artist);
    let first = if ca.is_empty() { String::new() } else { first_artist(&ca) };

    let mut want_t: Vec<String> = vec![norm(&ct)];
    if ct != title {
        want_t.push(norm(title));
    }
    let mut want_a: Vec<String> = Vec::new();
    let mut pairs: Vec<(String, String)> = Vec::new();
    if !ca.is_empty() {
        want_a.push(ca.clone());
        pairs.push((ct.clone(), ca.clone()));
        if !first.is_empty() && first != ca {
            want_a.push(first.clone());
            pairs.push((ct.clone(), first.clone()));
        }
    }
    if let Some((p1, p2)) = split_dash(&ct) {
        want_t.push(norm(&p1));
        want_t.push(norm(&p2));
        want_a.push(p1.clone());
        want_a.push(p2.clone());
        pairs.push((p2.clone(), p1.clone()));
        pairs.push((p1, p2));
    }

    let mut qs: Vec<String> = Vec::new();
    let mut add = |q: String| {
        if !qs.contains(&q) {
            qs.push(q);
        }
    };
    for (t, a) in &pairs {
        add(format!("/api/search?track_name={}&artist_name={}", escape(t), escape(a)));
    }
    if !ca.is_empty() {
        add(format!("/api/search?q={}", escape(&format!("{} {}", ca, ct))));
    }
    add(format!("/api/search?q={}", escape(&ct)));
    if ct != title {
        add(format!("/api/search?q={}", escape(title)));
    }
    (qs, want_t, want_a)
}

fn f64_of(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
}

fn str_of<'a>(v: &'a serde_json::Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

/// Looks for the lyrics. `fetch` gets a path with a query ("/api/search?...") and returns the body of the answer.
pub fn resolve(req: &LyrRequest, fetch: &mut dyn FnMut(&str) -> Result<String, String>) -> LyrResult {
    let dur = req.dur as f64;
    let (qs, want_t, want_a) = queries(&req.title, &req.artist);

    let mut best: Option<serde_json::Value> = None;
    let mut best_score = -999.0f64;
    let (mut ok_n, mut fail_n, mut tries) = (0, 0, 0);
    for q in &qs {
        if tries >= 7 {
            break;
        }
        tries += 1;
        let body = match fetch(q) {
            Ok(b) => b,
            Err(_) => {
                fail_n += 1;
                if fail_n >= 2 && ok_n == 0 {
                    break;
                }
                continue;
            }
        };
        let arr: Vec<serde_json::Value> = match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(serde_json::Value::Array(a)) => a,
            Ok(v) if v.is_object() => vec![v],
            _ => {
                fail_n += 1;
                if fail_n >= 2 && ok_n == 0 {
                    break;
                }
                continue;
            }
        };
        ok_n += 1;
        for c in &arr {
            let synced = str_of(c, "syncedLyrics");
            let plain = str_of(c, "plainLyrics");
            let (has_s, has_p) = (!synced.trim().is_empty(), !plain.trim().is_empty());
            if !(has_s || has_p) {
                continue;
            }
            let ts = title_score(str_of(c, "trackName"), &want_t);
            if ts == 0 {
                continue;
            }
            let am = want_a.iter().any(|wa| artist_match(wa, str_of(c, "artistName")));
            let cdur = c.get("duration").and_then(f64_of).unwrap_or(0.0);
            let mut dm = 0;
            if dur > 1.0 && cdur > 0.0 {
                let dd = (cdur - dur).abs();
                dm = if dd <= 2.5 {
                    3
                } else if dd <= 6.0 {
                    2
                } else if dd <= 12.0 {
                    1
                } else {
                    0
                };
            }
            if !want_a.is_empty() && !am && dm == 0 {
                continue;
            }
            let mut score = ts as f64 * 3.0 + dm as f64 * 3.0;
            if am {
                score += 5.0;
            }
            if has_s {
                score += 6.0;
            }
            if has_p {
                score += 1.0;
            }
            if has_s {
                // a synced text that ends half-way through the song is worse than a complete one
                let (last, n) = lrc_stat(synced);
                let mut refd = cdur;
                if refd < 30.0 && dur > 30.0 {
                    refd = dur;
                }
                if refd > 30.0 && n >= 2 && (last as f64 / refd) < 0.55 {
                    score -= 8.0;
                }
            }
            if score > best_score {
                best_score = score;
                best = Some(c.clone());
            }
        }
        if best.is_some() && best_score >= 24.0 {
            break;
        }
    }

    let best = match best {
        Some(b) => b,
        None => return LyrResult::bare(&req.key, if ok_n == 0 && fail_n > 0 { LyrState::Err } else { LyrState::None }),
    };
    let synced = str_of(&best, "syncedLyrics");
    let plain = str_of(&best, "plainLyrics");
    if !synced.trim().is_empty() {
        let (times, texts) = parse_lrc(synced);
        let mut use_synced = times.len() >= 2;
        if use_synced && !plain.trim().is_empty() {
            // the synced text has far fewer lines than the plain one: it is only a piece of the song, show the whole plain text
            let pn = plain.lines().filter(|l| !l.trim().is_empty()).count();
            if pn >= 8 && (times.len() as f32) < pn as f32 * 0.6 {
                use_synced = false;
            }
        }
        if use_synced {
            return LyrResult { key: req.key.clone(), state: LyrState::Ok, synced: true, times, texts };
        }
    }
    if !plain.trim().is_empty() {
        let texts: Vec<String> = plain.lines().map(|l| l.trim_end().to_string()).collect();
        return LyrResult { key: req.key.clone(), state: LyrState::Ok, synced: false, times: Vec::new(), texts };
    }
    LyrResult::bare(&req.key, LyrState::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_titles() {
        assert_eq!(clean_title("Blinding Lights (Official Video)"), "Blinding Lights");
        assert_eq!(clean_title("Song [Remastered 2011]"), "Song");
        assert_eq!(clean_title("Song (feat. Someone) (Live)"), "Song");
        assert_eq!(clean_title("Song - Remastered 2011"), "Song");
        assert_eq!(clean_title("Song feat. Someone Else"), "Song");
        assert_eq!(clean_title("Песня (из фильма «Брат»)"), "Песня");
        // brackets without the words stay
        assert_eq!(clean_title("Song (Part 2)"), "Song (Part 2)");
        assert_eq!(clean_title("Artist - Song"), "Artist - Song");
        assert_eq!(clean_artist("The Weeknd - Topic"), "The Weeknd");
        assert_eq!(clean_artist("ArtistVEVO"), "Artist");
    }

    #[test]
    fn normalises_and_matches() {
        assert_eq!(norm("  Ёлка, Ёлка!  "), "елка елка");
        assert!(artist_match("The Weeknd", "Weeknd"));
        assert!(artist_match("Drake & Future", "Future"));
        assert!(!artist_match("Drake", "Eminem"));
        assert_eq!(title_score("Blinding Lights", &["blinding lights".to_string()]), 3);
        assert_eq!(title_score("Blinding Lights - Remix", &["blinding lights".to_string()]), 2);
        assert_eq!(title_score("Other", &["blinding lights".to_string()]), 0);
    }

    #[test]
    fn parses_lrc() {
        let lrc = "[ar:Someone]\n[00:12.50] First line\n[00:20.00][01:05.25]Twice <00:20.50>here\n[00:30.1]\n[1:00:00]\nnot a line";
        let (t, s) = parse_lrc(lrc);
        assert_eq!(s, vec!["First line", "Twice here", "Twice here"]);
        assert!((t[0] - 12.5).abs() < 1e-4 && (t[1] - 20.0).abs() < 1e-4 && (t[2] - 65.25).abs() < 1e-4);
        let (last, n) = lrc_stat(lrc);
        assert_eq!(n, 5);
        assert!((last - 65.25).abs() < 1e-3);
    }

    fn json(track: &str, artist: &str, dur: f64, synced: &str, plain: &str) -> String {
        serde_json::json!([{ "trackName": track, "artistName": artist, "duration": dur, "syncedLyrics": synced, "plainLyrics": plain }]).to_string()
    }

    #[test]
    fn finds_the_synced_text() {
        let req = LyrRequest { key: "k".into(), title: "Blinding Lights (Official Video)".into(), artist: "The Weeknd - Topic".into(), dur: 200.0 };
        let mut asked = Vec::new();
        let body = json("Blinding Lights", "The Weeknd", 200.0, "[00:10.00]one\n[00:20.00]two\n[03:00.00]three", "one\ntwo\nthree");
        let res = resolve(&req, &mut |q| {
            asked.push(q.to_string());
            Ok(body.clone())
        });
        assert_eq!(res.state, LyrState::Ok);
        assert!(res.synced);
        assert_eq!(res.texts, vec!["one", "two", "three"]);
        assert!(asked[0].contains("track_name=Blinding%20Lights") && asked[0].contains("artist_name=The%20Weeknd"));
        // a good match stops the search
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn falls_back_to_plain_and_reports_errors() {
        let req = LyrRequest { key: "k".into(), title: "Song".into(), artist: "Artist".into(), dur: 0.0 };
        let body = json("Song", "Artist", 100.0, "", "line one\nline two");
        let res = resolve(&req, &mut |_| Ok(body.clone()));
        assert_eq!(res.state, LyrState::Ok);
        assert!(!res.synced);
        assert_eq!(res.texts.len(), 2);

        let res = resolve(&req, &mut |_| Err("offline".to_string()));
        assert_eq!(res.state, LyrState::Err);

        let res = resolve(&req, &mut |_| Ok("[]".to_string()));
        assert_eq!(res.state, LyrState::None);
    }
}
