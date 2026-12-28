//! What the screenshot button needs besides Windows: the picture for the clipboard, the name of the file, the folder from
//! the settings, and which old pictures may go.

/// How many screenshots the island keeps in its own folder.
pub const KEEP: usize = 40;

/// The picture for the clipboard (`CF_DIB`): a header and 24 bits a pixel, the lowest line first, lines padded to 4 bytes.
/// (With 32 bits some programs would take the unused byte for transparency and paste an empty picture.)
pub fn dib24(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    const HEAD: usize = 40;
    let stride = (w * 3 + 3) & !3;
    let mut out = vec![0u8; HEAD + stride * h];
    let mut put = |at: usize, v: u32, n: usize| out[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
    put(0, HEAD as u32, 4);
    put(4, w as u32, 4);
    put(8, h as u32, 4);
    put(12, 1, 2); // planes
    put(14, 24, 2); // bits
    put(20, (stride * h) as u32, 4);
    for y in 0..h {
        let src = &bgra[(h - 1 - y) * w * 4..][..w * 4];
        let dst = &mut out[HEAD + y * stride..][..w * 3];
        for (d, s) in dst.chunks_exact_mut(3).zip(src.chunks_exact(4)) {
            d.copy_from_slice(&s[..3]);
        }
    }
    out
}

/// "Island_20261228_153000.png"; the second picture of the same second gets "_2".
pub fn file_name(year: u16, month: u16, day: u16, hour: u16, minute: u16, second: u16, n: u32) -> String {
    let again = if n > 1 { format!("_{n}") } else { String::new() };
    format!("Island_{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}{again}.png")
}

/// A name that `file_name` makes: only such files are ever thrown away.
pub fn is_own(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Island_").and_then(|r| r.strip_suffix(".png")) else { return false };
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = rest.split('_');
    let (Some(date), Some(time)) = (parts.next(), parts.next()) else { return false };
    let again = parts.next();
    digits(date, 8) && digits(time, 6) && again.is_none_or(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit())) && parts.next().is_none()
}

/// Of the island's own pictures (name, age: any number that grows with time) those beyond the newest `KEEP`.
pub fn too_many(mut files: Vec<(String, u64)>) -> Vec<String> {
    files.retain(|f| is_own(&f.0));
    files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    files.into_iter().skip(KEEP).map(|f| f.0).collect()
}

/// "%USERPROFILE%\Pictures" → the folder. A variable that does not exist stays as it is written.
pub fn expand_vars(text: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find('%').filter(|j| *j > 0).and_then(|j| value(&tail[..j]).map(|v| (j, v))) {
            Some((j, v)) => {
                out.push_str(&v);
                rest = &tail[j + 1..];
            }
            None => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_picture_starts_with_the_lowest_line_and_has_padded_rows() {
        // 1×2: a blue pixel above a red one (BGRA)
        let d = dib24(&[255, 0, 0, 255, 0, 0, 255, 255], 1, 2);
        assert_eq!(d.len(), 40 + 4 * 2);
        assert_eq!(d[0], 40);
        assert_eq!((d[4], d[8], d[14]), (1, 2, 24));
        assert_eq!(&d[40..43], &[0, 0, 255]); // the red one first
        assert_eq!(&d[44..47], &[255, 0, 0]);
    }

    #[test]
    fn only_the_islands_own_old_pictures_are_thrown_away() {
        assert_eq!(file_name(2026, 12, 28, 9, 5, 7, 1), "Island_20261228_090507.png");
        assert_eq!(file_name(2026, 12, 28, 9, 5, 7, 2), "Island_20261228_090507_2.png");
        assert!(is_own("Island_20261228_090507.png") && is_own("Island_20261228_090507_2.png"));
        for name in ["Island_holiday.png", "Island_20261228_090507.jpg", "Island_20261228_090507_copy.png", "my_20261228_090507.png", "Island_2026122_090507.png", "Island_20261228_090507_2_1.png", "Island_20261228_090507_.png"] {
            assert!(!is_own(name), "{name}");
        }
        let mut files: Vec<(String, u64)> = (0..KEEP as u64 + 3).map(|i| (file_name(2026, 1, 1, 0, 0, (i % 60) as u16, 1), i)).collect();
        files.push(("holiday.png".into(), 0));
        let gone = too_many(files);
        assert_eq!(gone.len(), 3);
        assert!(gone.iter().all(|n| n.ends_with("00.png") || n.ends_with("01.png") || n.ends_with("02.png")), "{gone:?}");
    }

    #[test]
    fn variables_of_windows_are_filled_in() {
        let v = |n: &str| (n == "USERPROFILE").then(|| r"C:\Users\a".to_string());
        assert_eq!(expand_vars(r"%USERPROFILE%\Pictures", &v), r"C:\Users\a\Pictures");
        assert_eq!(expand_vars("%NOPE%\\x 100% %", &v), "%NOPE%\\x 100% %");
        assert_eq!(expand_vars("", &v), "");
    }
}
