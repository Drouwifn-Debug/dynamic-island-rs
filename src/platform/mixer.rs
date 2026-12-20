//! The tab "Звук": the audio sessions of Windows (the volume mixer). Runs in its own thread.
//!
//! While the tab is open (`ON`) the thread lists the programs that make sound every 700 ms and sends the list to the
//! interface; the volume and mute commands of the user are carried out at once. Core Audio comes from the `windows` crate,
//! which exists on Windows only; elsewhere the COM part is an empty stub. The names of the processes come from the
//! process snapshot (it works for programs of any rights, like .NET's `ProcessName` in the old version).

use super::MediaMsg;
use dynamic_island::soundview::MixCmd;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};

/// The tab is open: the thread lists the programs (otherwise it only waits for commands).
pub static ON: AtomicBool = AtomicBool::new(false);

#[cfg(not(windows))]
pub fn spawn(_hwnd: isize, _msg: u32, _tx: Sender<MediaMsg>, _rx: Receiver<MixCmd>) {}

#[cfg(windows)]
pub fn spawn(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<MixCmd>) {
    let _ = std::thread::Builder::new().name("mixer".into()).spawn(move || {
        if let Err(e) = imp::run(hwnd, msg, tx, rx) {
            super::log(&format!("mixer thread stopped: {}", e));
        }
    });
}

/// pid -> name of the program: the file name of the process without ".exe" ("chrome.exe" -> "chrome").
#[cfg_attr(not(windows), allow(dead_code))]
fn process_names() -> HashMap<u32, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut map = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return map;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let file = String::from_utf16_lossy(&e.szExeFile[..len]);
            let name = match file.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() && ext.eq_ignore_ascii_case("exe") => stem.to_string(),
                _ => file,
            };
            map.insert(e.th32ProcessID, name);
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    map
}

/// Keeps the last volume of a program and the last mute of a program: ten drags of a slider are one command.
#[cfg_attr(not(windows), allow(dead_code))]
fn coalesce(cmds: Vec<MixCmd>) -> Vec<MixCmd> {
    let mut out: Vec<MixCmd> = Vec::new();
    for c in cmds {
        out.retain(|o| match (o, &c) {
            (MixCmd::Volume(a, _), MixCmd::Volume(b, _)) => !a.eq_ignore_ascii_case(b),
            (MixCmd::Mute(a, _), MixCmd::Mute(b, _)) => !a.eq_ignore_ascii_case(b),
            _ => true,
        });
        out.push(c);
    }
    out
}

#[cfg(windows)]
mod imp {
    use super::{coalesce, process_names, MediaMsg, MixCmd, Receiver, Sender, ON};
    use dynamic_island::soundview::{merge, MixItem, RawSession};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use windows::core::{Interface, Result};
    use windows::Win32::Media::Audio::{eMultimedia, eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    /// A session with what is needed to read and change it.
    struct Sess {
        vol: ISimpleAudioVolume,
        pid: u32,
        system: bool,
        active: bool,
    }

    /// The audio sessions of the default sound device (the ones that have expired are left out).
    unsafe fn sessions() -> Result<Vec<Sess>> {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let manager = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        let n = list.GetCount()?;
        let mut out = Vec::new();
        for i in 0..n {
            let Ok(ctl) = list.GetSession(i) else { continue };
            let (Ok(c2), Ok(vol)) = (ctl.cast::<IAudioSessionControl2>(), ctl.cast::<ISimpleAudioVolume>()) else { continue };
            let state = ctl.GetState().ok();
            if matches!(state, Some(s) if s == AudioSessionStateExpired) {
                continue;
            }
            out.push(Sess {
                vol,
                pid: c2.GetProcessId().unwrap_or(0),
                // S_OK means "yes, this is the session of the sounds of Windows"
                system: c2.IsSystemSoundsSession().0 == 0,
                active: matches!(state, Some(s) if s == AudioSessionStateActive),
            });
        }
        Ok(out)
    }

    fn list() -> Result<Vec<MixItem>> {
        let names = process_names();
        let mut raw = Vec::new();
        for s in unsafe { sessions()? } {
            let (Ok(vol), Ok(muted)) = (unsafe { s.vol.GetMasterVolume() }, unsafe { s.vol.GetMute() }) else { continue };
            raw.push(RawSession { name: if s.system { String::new() } else { names.get(&s.pid).cloned().unwrap_or_default() }, system: s.system, vol, muted: muted.as_bool(), active: s.active });
        }
        Ok(merge(&raw))
    }

    /// Carries out the commands on every session of the program they name.
    fn apply(cmds: &[MixCmd], failed: &mut bool) {
        let names = process_names();
        let sessions = match unsafe { sessions() } {
            Ok(s) => s,
            Err(e) => {
                if !*failed {
                    *failed = true;
                    super::super::log(&format!("mixer: cannot list the sessions: {}", e));
                }
                return;
            }
        };
        for s in sessions {
            let name = if s.system { String::new() } else { names.get(&s.pid).cloned().unwrap_or_default() };
            for c in cmds {
                let target = match c {
                    MixCmd::Volume(n, _) | MixCmd::Mute(n, _) => n,
                };
                let hit = if target.is_empty() { s.system } else { !s.system && !name.is_empty() && name.eq_ignore_ascii_case(target) };
                if !hit {
                    continue;
                }
                let res = match c {
                    MixCmd::Volume(_, v) => unsafe { s.vol.SetMasterVolume((*v).clamp(0.0, 1.0), std::ptr::null()) },
                    MixCmd::Mute(_, m) => unsafe { s.vol.SetMute(*m, std::ptr::null()) },
                };
                if let Err(e) = res {
                    if !*failed {
                        *failed = true;
                        super::super::log(&format!("mixer: cannot change '{}': {}", target, e));
                    }
                }
            }
        }
    }

    pub fn run(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<MixCmd>) -> Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut was_on = false;
        let mut last: Vec<MixItem> = Vec::new();
        let mut listed = Instant::now();
        let mut failed = false;
        let mut logged = false;
        loop {
            let mut cmds: Vec<MixCmd> = Vec::new();
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(c) => {
                    cmds.push(c);
                    while let Ok(c) = rx.try_recv() {
                        cmds.push(c);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if !cmds.is_empty() {
                apply(&coalesce(cmds), &mut failed);
            }
            if !ON.load(Ordering::Acquire) {
                was_on = false;
                continue;
            }
            if was_on && listed.elapsed() < Duration::from_millis(700) {
                continue;
            }
            listed = Instant::now();
            match list() {
                Ok(items) => {
                    if !logged {
                        logged = true;
                        let names: Vec<&str> = items.iter().map(|i| if i.system { "(system)" } else { i.name.as_str() }).collect();
                        super::super::log(&format!("mixer: {} programs: {}", items.len(), names.join(", ")));
                    }
                    // the first list after the tab was opened is always sent; later ones only when something changed
                    if !was_on || items != last {
                        last = items.clone();
                        if tx.send(MediaMsg::Mix(items)).is_ok() {
                            unsafe {
                                PostMessageW(hwnd, msg, 0, 0);
                            }
                        }
                    }
                }
                Err(e) => {
                    if !failed {
                        failed = true;
                        super::super::log(&format!("mixer: cannot list the sessions: {}", e));
                    }
                }
            }
            was_on = true;
        }
    }
}
