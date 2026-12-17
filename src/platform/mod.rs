//! The Windows layer: window, screen grab, tray, media session, volume.

use dynamic_island::media::{Cover, MediaState};

/// What the media thread tells the interface.
pub enum MediaMsg {
    State(MediaState),
    Cover(Option<Cover>),
    /// volume 0..1 and whether the sound is muted
    Volume(f32, bool),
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
