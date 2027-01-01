//! "Настройки в файл": everything the island remembers goes into one JSON file and back.
//! Pinned clipboard texts and the link of the calendar are secrets: they stay out unless the person says otherwise.

use serde_json::{json, Map, Value};

/// The files of the data folder that make up the settings.
pub const FILES: [&str; 8] = ["settings.txt", "todos.txt", "events.txt", "pins.txt", "cities.txt", "sites.txt", "shelf.txt", "drawer.txt"];
const APP: &str = "DynamicIslandRs";
const SECRET_LINE: &str = "icsUrl=";
/// a settings file is never bigger than this
pub const MAX_SIZE: u64 = 5 * 1024 * 1024;

fn secret_line(l: &str) -> bool {
    l.starts_with(SECRET_LINE) && l.len() > SECRET_LINE.len()
}

/// Is there anything that should not leave the computer without asking?
pub fn has_secrets(files: &[(String, String)]) -> bool {
    files.iter().any(|(n, t)| (n == "pins.txt" && !t.trim().is_empty()) || (n == "settings.txt" && t.lines().any(secret_line)))
}

pub fn pack(files: &[(String, String)], with_secrets: bool) -> String {
    let mut map = Map::new();
    for (name, text) in files {
        if !FILES.contains(&name.as_str()) || (!with_secrets && name == "pins.txt") {
            continue;
        }
        let text = if !with_secrets && name == "settings.txt" {
            text.lines().filter(|l| !l.starts_with(SECRET_LINE)).map(|l| format!("{l}\n")).collect()
        } else {
            text.clone()
        };
        map.insert(name.clone(), Value::String(text));
    }
    serde_json::to_string_pretty(&json!({ "app": APP, "version": 1, "files": map })).unwrap_or_default()
}

/// The files of a backup. Unknown names are ignored.
pub fn unpack(text: &str) -> Result<Vec<(String, String)>, &'static str> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| "это не JSON")?;
    if v.get("app").and_then(Value::as_str) != Some(APP) {
        return Err("в файле нет настроек островка");
    }
    let files = v.get("files").and_then(Value::as_object).ok_or("в файле нет настроек островка")?;
    let out: Vec<(String, String)> = FILES.iter().filter_map(|n| files.get(*n).and_then(Value::as_str).map(|t| (n.to_string(), t.to_string()))).collect();
    if out.is_empty() {
        return Err("в файле нет настроек островка");
    }
    Ok(out)
}

/// The restored settings; a calendar link that the backup left out stays as it is now.
pub fn keep_secret(current: &str, restored: &str) -> String {
    if restored.lines().any(|l| l.starts_with(SECRET_LINE)) {
        return restored.to_string();
    }
    let mut out = restored.trim_end().to_string();
    for l in current.lines().filter(|l| secret_line(l)) {
        out.push('\n');
        out.push_str(l);
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<(String, String)> {
        [("settings.txt", "theme=ocean\nicsUrl=https://x/secret.ics\n"), ("pins.txt", "\"пароль\"\n"), ("todos.txt", "01\t0\tмолоко\n")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn secrets_stay_out_unless_asked() {
        assert!(has_secrets(&files()));
        let safe = pack(&files(), false);
        assert!(!safe.contains("secret") && !safe.contains("пароль"));
        let back = unpack(&safe).unwrap();
        assert_eq!(back.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["settings.txt", "todos.txt"]);
        assert_eq!(keep_secret("icsUrl=https://x/secret.ics\n", &back[0].1), "theme=ocean\nicsUrl=https://x/secret.ics\n");
        let all = unpack(&pack(&files(), true)).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].1.contains("secret"));
    }

    #[test]
    fn foreign_files_are_refused() {
        for bad in ["", "[]", "{\"files\":{}}", "{\"app\":\"DynamicIslandRs\",\"files\":{\"../x\":\"1\"}}"] {
            assert!(unpack(bad).is_err(), "{bad}");
        }
        assert!(!has_secrets(&[("settings.txt".into(), "icsUrl=\n".into())]));
    }
}
