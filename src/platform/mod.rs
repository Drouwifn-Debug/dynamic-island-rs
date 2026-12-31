//! The Windows layer: window, screen grab, tray, media session, volume.

use dynamic_island::lyrics::LyrResult;
use dynamic_island::media::{Cover, MediaState};
use dynamic_island::shelfview::FilePic;
use dynamic_island::soundview::MixItem;
use dynamic_island::sysview::SysSample;
use dynamic_island::weather::{CityResult, WxResult};

/// What the media thread tells the interface.
pub enum MediaMsg {
    State(MediaState),
    Cover(Option<Cover>),
    /// volume 0..1 and whether the sound is muted
    Volume(f32, bool),
    /// the answer of the lyrics thread
    Lyrics(LyrResult),
    /// the load of the system (only while the tab "Система" is open)
    Sys(SysSample),
    /// the programs that make sound (only while the tab "Звук" is open)
    Mix(Vec<MixItem>),
    /// the small picture of a site for the tab "Сайты": the host, and width, height and RGBA (None = the internet did not give one)
    Favicon(String, Option<(u32, u32, Vec<u8>)>),
    /// the forecast for the tab "Погода"
    Weather(WxResult),
    /// the found cities for its search card
    Cities(CityResult),
    /// the calendar by link: the link that was asked for and the text of the file (None = not loaded)
    Ics(String, Option<String>),
    /// the picture of a file on the shelf: the path that was asked for (None = Windows gave none)
    ShelfPic(String, Option<FilePic>),
    /// the screenshot is written: its file (None = it could not be saved), and whether it is on the clipboard
    Shot(Option<String>, bool),
    /// a cover found on the internet: the title and the artist it was asked for
    NetCover(String, String, Cover),
    /// the Windows icon for a shortcut of the side drawer
    SideIcon(String, Option<FilePic>),
    /// a shortcut of the side drawer was launched: its place and whether Windows did it
    SideLaunched(usize, bool),
}

/// A tiny log file (%LOCALAPPDATA%\\DynamicIslandRs\\log.txt): the program has no console, so this is how errors can be seen.
pub fn log(text: &str) {
    use std::io::Write;
    let dir = match std::env::var("LOCALAPPDATA") {
        Ok(d) => std::path::PathBuf::from(d).join("DynamicIslandRs"),
        Err(_) => return,
    };
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("log.txt");
    if std::fs::metadata(&file).map(|m| m.len() > 200_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&file);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{}] {}", t, text);
    }
}

/// Small settings of the user: one `name=value` per line in %LOCALAPPDATA%\\DynamicIslandRs\\settings.txt.
fn settings_path() -> Option<std::path::PathBuf> {
    std::env::var("LOCALAPPDATA").ok().map(|d| std::path::PathBuf::from(d).join("DynamicIslandRs").join("settings.txt"))
}

pub fn load_setting(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(settings_path()?).ok()?;
    text.lines().find_map(|l| l.strip_prefix(name).and_then(|r| r.strip_prefix('=')).map(|v| v.trim().to_string()))
}

pub fn save_setting(name: &str, value: &str) {
    let Some(path) = settings_path() else { return };
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut out: Vec<String> = old.lines().filter(|l| !l.starts_with(&format!("{}=", name)) && !l.trim().is_empty()).map(|l| l.to_string()).collect();
    out.push(format!("{}={}", name, value));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, out.join("\n") + "\n");
}

/// A small file of the user (tasks, events) in %LOCALAPPDATA%\\DynamicIslandRs.
fn data_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::var("LOCALAPPDATA").ok().map(|d| std::path::PathBuf::from(d).join("DynamicIslandRs").join(name))
}

/// The text of a file, "" if there is none yet.
#[cfg_attr(not(any(windows, fakewin)), allow(dead_code))]
pub fn load_file(name: &str) -> String {
    data_path(name).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// The text of a file, `None` if there is no such file (yet).
#[cfg_attr(not(any(windows, fakewin)), allow(dead_code))]
pub fn load_file_opt(name: &str) -> Option<String> {
    data_path(name).and_then(|p| std::fs::read_to_string(p).ok())
}

/// Writes the file (first to a neighbour, then renamed, so that a crash never leaves half a file).
#[cfg_attr(not(any(windows, fakewin)), allow(dead_code))]
pub fn save_file(name: &str, text: &str) {
    let Some(path) = data_path(name) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::write(&path, text);
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(any(windows, fakewin))]
mod drawer;
#[cfg(any(windows, fakewin))]
mod magnifier;
#[cfg(any(windows, fakewin))]
mod mixer;
#[cfg(any(windows, fakewin))]
mod net;
#[cfg(any(windows, fakewin))]
mod screen;
#[cfg(any(windows, fakewin))]
mod shelf;
#[cfg(any(windows, fakewin))]
mod sys;
#[cfg(any(windows, fakewin))]
mod win;
#[cfg(any(windows, fakewin))]
mod winrt;

#[cfg(any(windows, fakewin))]
pub use win::run;

#[cfg(not(any(windows, fakewin)))]
pub fn run() {
    eprintln!("Dynamic Island works on Windows only. On Linux you can look at it with:  cargo run --release --example preview");
}
