//! The buttons of the screen on the tab "Полка": a screenshot goes to the clipboard and to a file; a piece of the screen and
//! a recording are asked of Windows with its own keys.

use super::{log, MediaMsg};
use dynamic_island::shot;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Win + Shift + S: the "snip" of the system
pub const AREA: [VIRTUAL_KEY; 3] = [VK_LWIN, VK_SHIFT, b'S' as VIRTUAL_KEY];
/// Win + Alt + R: the Xbox Game Bar starts or stops a recording (it has to be on in the settings of Windows)
pub const RECORD: [VIRTUAL_KEY; 3] = [VK_LWIN, VK_MENU, b'R' as VIRTUAL_KEY];

/// CF_DIB
const CF_PICTURE: u32 = 8;

/// Presses the keys together and lets them go.
pub unsafe fn chord(keys: &[VIRTUAL_KEY]) {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
    };
    let all: Vec<INPUT> = keys.iter().map(|k| key(*k, false)).chain(keys.iter().rev().map(|k| key(*k, true))).collect();
    if SendInput(all.len() as u32, all.as_ptr(), size_of::<INPUT>() as i32) != all.len() as u32 {
        log("screen: Windows did not take the keys");
    }
}

/// Puts the picture on the clipboard. Another program may hold it for a moment: it is asked again a few times.
pub unsafe fn to_clipboard(hwnd: HWND, bgra: &[u8], w: usize, h: usize) -> bool {
    let dib = shot::dib24(bgra, w, h);
    let mem = GlobalAlloc(GMEM_MOVEABLE, dib.len());
    if mem.is_null() {
        return false;
    }
    let p = GlobalLock(mem) as *mut u8;
    if p.is_null() {
        GlobalFree(mem);
        return false;
    }
    std::ptr::copy_nonoverlapping(dib.as_ptr(), p, dib.len());
    GlobalUnlock(mem);
    let open = (0..6).any(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        OpenClipboard(hwnd) != 0
    });
    if !open {
        GlobalFree(mem);
        return false;
    }
    EmptyClipboard();
    // the clipboard owns the memory after this
    let taken = !SetClipboardData(CF_PICTURE, mem).is_null();
    if !taken {
        GlobalFree(mem);
    }
    CloseClipboard();
    taken
}

/// "shotDir" of the settings (with %VARIABLES%), else the island's own folder (not "Pictures": Windows may keep programs out
/// of it). The second value: the folder is the island's own, old pictures are thrown away there.
fn folder() -> Option<(PathBuf, bool)> {
    let chosen = super::load_setting("shotDir").map(|v| shot::expand_vars(&v, &|n| std::env::var(n).ok())).filter(|v| !v.is_empty());
    match chosen {
        Some(dir) => Some((PathBuf::from(dir), false)),
        None => std::env::var("LOCALAPPDATA").ok().map(|d| (PathBuf::from(d).join("DynamicIslandRs").join("Screenshots"), true)),
    }
}

/// Writes the picture to a PNG file on a thread of its own and tells the interface which file it became.
pub fn save(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, bgra: Vec<u8>, w: u32, h: u32, on_clipboard: bool) {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        GetLocalTime(&mut t);
    }
    let _ = std::thread::Builder::new().name("shot".into()).spawn(move || {
        let file = write(&bgra, w, h, &t);
        if tx.send(MediaMsg::Shot(file, on_clipboard)).is_ok() {
            unsafe {
                PostMessageW(hwnd as HWND, msg, 0, 0);
            }
        }
    });
}

fn write(bgra: &[u8], w: u32, h: u32, t: &SYSTEMTIME) -> Option<String> {
    let (dir, own) = folder()?;
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log(&format!("screenshot: cannot make the folder {}: {}", dir.display(), e));
        return None;
    }
    let path = (1..100).map(|n| dir.join(shot::file_name(t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, n))).find(|p| !p.exists())?;
    let rgb: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    if let Err(e) = image::save_buffer_with_format(&path, &rgb, w, h, image::ExtendedColorType::Rgb8, image::ImageFormat::Png) {
        log(&format!("screenshot: cannot save {}: {}", path.display(), e));
        return None;
    }
    if own {
        prune(&dir);
    }
    path.to_str().map(str::to_string)
}

/// Keeps the island's folder small: the newest 40 pictures stay.
fn prune(dir: &std::path::Path) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let files = list
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            let age = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
            Some((e.file_name().into_string().ok()?, age))
        })
        .collect();
    for name in shot::too_many(files) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}
