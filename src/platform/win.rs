//! The window of the island: a layered, always-on-top window that is as big as the island (plus its shadow) and is
//! moved / resized with every frame. Pixels with zero alpha let the mouse through, so the island never blocks anything.

use super::{drawer, log, magnifier, mixer, net, screen, shelf, sys, winrt, MediaMsg};
use dynamic_island::backup;
use dynamic_island::calendar::{days_from_civil, parts, stamp, Mins, Now};
use dynamic_island::ics;
use dynamic_island::moreview::HOTKEYS;
use dynamic_island::field::{Key, Mods};
use dynamic_island::liveglass::{self, LivePic};
use dynamic_island::lyrics::LyrRequest;
use dynamic_island::media::Cmd;
use dynamic_island::pill::{Battery, Clock};
use dynamic_island::shelfview::ScreenAct;
use dynamic_island::soundview::MixCmd;
use dynamic_island::text::Fonts;
use dynamic_island::ui::{App, Frame, Phase, Request};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Ole::OleInitialize;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// the clipboard changed (the window is on the list of listeners: `AddClipboardFormatListener`)
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
pub(super) const WM_MEDIA: u32 = WM_APP + 1;
const WM_FRAME: u32 = WM_APP + 3;
const WM_TRAY: u32 = WM_APP + 2;
/// a dialog was asked for: it runs its own message loop, so it is opened while the state is not borrowed
const WM_ASKED: u32 = WM_APP + 4;
/// a new live picture of the screen under the island (the thread of the magnifier)
const WM_LIVE: u32 = WM_APP + 5;
/// files were dropped on the island: they wait in `shelf::take_dropped`
const WM_DROPPED: u32 = WM_APP + 6;
/// a tile of the shelf was pulled away: the drag runs a message loop of its own, so it starts while the state is free
const WM_DRAG_OUT: u32 = WM_APP + 7;
/// a new live picture of the screen under the side drawer
const WM_SIDE_LIVE: u32 = WM_APP + 8;
/// files or links were dropped on the side drawer
const WM_SIDE_DROPPED: u32 = WM_APP + 9;
const ASK_BACKUP: usize = 1;
const ASK_RESTORE: usize = 2;
/// "+" of the side drawer
const ASK_SIDE: usize = 3;
const HOTKEY_ID: i32 = 1;
/// the calendar by link is read again after this long; sooner when it could not be loaded
const ICS_EVERY: Duration = Duration::from_secs(30 * 60);
const ICS_RETRY: Duration = Duration::from_secs(5 * 60);
/// a dialog is open: no second one
static DIALOG: AtomicBool = AtomicBool::new(false);
const TIMER_ID: usize = 1;
/// once a second: the clock and the battery
const TIMER_SLOW: usize = 2;
/// another program holds the clipboard open: the history reads it again in a moment
const TIMER_CLIP: usize = 3;
/// a button of the screen on the shelf: it acts once the island has closed
const TIMER_SCREEN: usize = 4;
/// while the panel is open: the mouse button and Esc, for a click elsewhere (the window does not have the focus)
const TIMER_WATCH: usize = 5;
/// timer_ms value that means: frames are paced by the screen refresh (the pacer thread), not by a timer
const PACED: u32 = 1;
static PACE_ON: AtomicBool = AtomicBool::new(false);
static PACE_PENDING: AtomicBool = AtomicBool::new(false);
const CMD_AUTOSTART: usize = 1;
const CMD_OPEN: usize = 3;
const CMD_EXIT: usize = 2;
const CMD_LOGS: usize = 4;
pub(super) const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_NAME: &str = "DynamicIslandRs";

pub(super) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------------------------- the bitmap of the window

pub(super) struct Dib {
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Dib {
    /// Is the frame on the screen (at `at`: x, y, width, height) to be seen in this picture of the screen?
    pub(super) unsafe fn shows_in(&self, at: (i32, i32, u32, u32), pic: &LivePic) -> bool {
        let (x, y, w, h) = at;
        if self.bits.is_null() || w == 0 {
            return false;
        }
        let stride = self.w as usize * 4;
        let shown = std::slice::from_raw_parts(self.bits, stride * self.h as usize);
        liveglass::shows_itself(pic, shown, stride, x, y, w as usize, h as usize)
    }

    pub(super) fn new() -> Dib {
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        Dib { dc, bmp: null_mut(), bits: null_mut(), w: 0, h: 0 }
    }

    /// One bitmap that is big enough for the largest frame is reused (a frame uses its upper left corner).
    fn ensure(&mut self, w: i32, h: i32) -> bool {
        if !self.bmp.is_null() && w <= self.w && h <= self.h {
            return true;
        }
        let (nw, nh) = (w.max(self.w) + 16, h.max(self.h) + 16);
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = nw;
            bi.bmiHeader.biHeight = -nh; // top-down
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bmp = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                return false;
            }
            SelectObject(self.dc, bmp as _);
            if !self.bmp.is_null() {
                DeleteObject(self.bmp as _);
            }
            self.bmp = bmp;
            self.bits = bits as *mut u8;
            self.w = nw;
            self.h = nh;
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------- state

struct State {
    hwnd: HWND,
    app: App,
    rx: Receiver<MediaMsg>,
    tx_cmd: Sender<Cmd>,
    tx_mix: Sender<MixCmd>,
    tx_lyr: Sender<LyrRequest>,
    tx_icon: Sender<String>,
    tx_wx: Sender<dynamic_island::weather::WxRequest>,
    tx_city: Sender<dynamic_island::weather::CityRequest>,
    tx_ics: Sender<String>,
    /// files whose pictures the shelf wants
    tx_pic: Sender<String>,
    /// for the threads that are started when they are needed (the screenshot)
    tx_media: Sender<MediaMsg>,
    /// the button of the screen that was pressed, until its timer
    screen_act: Option<ScreenAct>,
    /// the file that is about to be dragged away
    drag_out: Option<String>,
    /// when the calendar by link is read next
    ics_due: Option<Instant>,
    /// hidden over a full screen program
    hidden: bool,
    /// TIMER_WATCH is running
    watching: bool,
    /// the panel was open when the button went down on the icon in the tray
    tray_was_open: bool,
    /// the live picture of what lies under the island (None: Windows does not give one)
    live: Option<magnifier::Grabber>,
    /// what has been done so far about pictures with the island in them
    cure: u8,
    /// where the frame on the screen is: x, y, width, height (its pixels are in `dib`)
    frame_at: (i32, i32, u32, u32),
    /// what moves now needs no more than ~70 frames a second
    slow: bool,
    dib: Dib,
    last: Instant,
    timer_ms: u32,
    tracking: bool,
    shown: bool,
    scale: f32,
    pacer: Option<std::thread::Thread>,
    anim_start: Option<Instant>,
    anim_frames: u32,
    anim_present_ms: f32,
    /// the side drawer, a window of its own (None: it could not be made)
    side: Option<drawer::Side>,
    /// Esc went to a text box: the drawer does not get it while it is held
    esc_taken: bool,
    /// a text box has the keyboard: the window is active, the program that had the keyboard before is remembered
    kbd: bool,
    prev_fg: HWND,
    /// the first half of a character outside the basic plane (WM_CHAR delivers UTF-16)
    hi_surrogate: u16,
    /// how many times the history has already tried to read a clipboard that was busy
    clip_tries: u8,
}

thread_local! {
    static ST: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Where the pointer was when the mouse message being handled was made. By the time it is handled (a frame may have been
/// drawing) the pointer can be somewhere else, and a quick click would land beside the button it was aimed at.
pub(super) fn message_pos() -> (i32, i32) {
    let p = unsafe { GetMessagePos() };
    (p as u16 as i16 as i32, (p >> 16) as u16 as i16 as i32)
}

/// Puts a frame into a layered window, at the place it names.
pub(super) unsafe fn show_frame(hwnd: HWND, dib: &mut Dib, f: &Frame) -> bool {
    if f.w == 0 || f.h == 0 || !dib.ensure(f.w as i32, f.h as i32) {
        return false;
    }
    let stride = dib.w as usize * 4;
    let row = f.w as usize * 4;
    for y in 0..f.h as usize {
        std::ptr::copy_nonoverlapping(f.bgra.as_ptr().add(y * row), dib.bits.add(y * stride), row);
    }
    let pt = POINT { x: f.x, y: f.y };
    let size = SIZE { cx: f.w as i32, cy: f.h as i32 };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    UpdateLayeredWindow(hwnd, null_mut(), &pt, &size, dib.dc, &src, 0, &blend, ULW_ALPHA);
    true
}

unsafe fn present(st: &mut State, f: &Frame) {
    if !show_frame(st.hwnd, &mut st.dib, f) {
        return;
    }
    st.frame_at = (f.x, f.y, f.w, f.h);
    if !st.shown {
        st.shown = true;
        ShowWindow(st.hwnd, SW_SHOWNOACTIVATE);
    }
}

/// WDA_EXCLUDEFROMCAPTURE (Windows 10 2004+; older versions just fail): no picture of the screen has the window in it.
pub(super) const HIDDEN_FROM_CAPTURE: u32 = 0x11;

/// Grabs a piece of the screen (BGRA). The island itself is excluded from the grab while it is taken (`hidden` = it is
/// excluded for good already).
pub(super) unsafe fn capture(hwnd: HWND, x: i32, y: i32, wd: i32, ht: i32, hidden: bool) -> Option<Vec<u8>> {
    if wd <= 0 || ht <= 0 {
        return None;
    }
    if !hidden {
        SetWindowDisplayAffinity(hwnd, HIDDEN_FROM_CAPTURE);
        // it counts from the next picture of the screen on
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    }
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = wd;
    bi.bmiHeader.biHeight = -ht;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut core::ffi::c_void = null_mut();
    let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let mut out = None;
    if !bmp.is_null() && !bits.is_null() {
        let old = SelectObject(mem, bmp as _);
        if BitBlt(mem, 0, 0, wd, ht, screen, x, y, SRCCOPY | CAPTUREBLT) != 0 {
            let n = wd as usize * ht as usize * 4;
            let mut v = vec![0u8; n];
            std::ptr::copy_nonoverlapping(bits as *const u8, v.as_mut_ptr(), n);
            out = Some(v);
        }
        SelectObject(mem, old);
    }
    if !bmp.is_null() {
        DeleteObject(bmp as _);
    }
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
    if !hidden {
        SetWindowDisplayAffinity(hwnd, 0); // WDA_NONE
    }
    out
}

/// Whether a live picture of the screen is free of the island. Windows may fail to leave it out: the glass would show
/// itself over and over (a dark smear with the labels glowing behind themselves). Then something is done about it.
unsafe fn clean(st: &mut State, pic: &LivePic) -> bool {
    if !st.dib.shows_in(st.frame_at, pic) {
        return true;
    }
    st.cure += 1;
    match st.cure {
        1 => log("magnifier: the island is in its own picture, a new magnifier"),
        2 => {
            log("magnifier: still in the picture: the island is hidden from screen capture (screenshots will not show it)");
            SetWindowDisplayAffinity(st.hwnd, HIDDEN_FROM_CAPTURE);
            windows_sys::Win32::Graphics::Dwm::DwmFlush();
        }
        3 | 4 => {}
        _ => {
            log("magnifier: still in the picture, the glass keeps a still picture");
            if let Some(g) = st.live.take() {
                g.watch(magnifier::ISLAND, None, 0);
                g.watch(magnifier::SIDE, None, 0);
            }
            st.app.drop_live();
            return false;
        }
    }
    // (a new one also sends a new picture, changed or not)
    if let Some(g) = &st.live {
        g.renew(magnifier::ISLAND);
    }
    false
}

/// The hotkey of the settings ("Ctrl+Alt+I"); the tab says so when another program has it.
unsafe fn register_hotkey(st: &mut State) {
    UnregisterHotKey(st.hwnd, HOTKEY_ID);
    let mut mods = MOD_NOREPEAT;
    let mut vk = 0u32;
    for part in HOTKEYS[st.app.prefs().hotkey].split('+') {
        match part {
            "Ctrl" => mods |= MOD_CONTROL,
            "Alt" => mods |= MOD_ALT,
            "Shift" => mods |= MOD_SHIFT,
            "Space" => vk = VK_SPACE as u32,
            k if k.len() == 1 => vk = k.as_bytes()[0] as u32,
            _ => {}
        }
    }
    let busy = vk != 0 && RegisterHotKey(st.hwnd, HOTKEY_ID, mods, vk) == 0;
    if busy {
        log("hotkey: another program has it");
    }
    st.app.set_hotkey_busy(busy);
}

/// Asks the thread of the calendar for the file of the link (if there is one).
fn request_ics(st: &mut State) {
    let url = st.app.prefs().ics_url.clone();
    if url.is_empty() {
        st.ics_due = None;
        return;
    }
    st.ics_due = Some(Instant::now() + ICS_EVERY);
    let _ = st.tx_ics.send(url);
}

/// A time in UTC as the clock of this computer shows it.
fn utc_to_local(t: Mins) -> Mins {
    let (y, m, d, h, min) = parts(t);
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        utc.wYear = y as u16;
        utc.wMonth = m as u16;
        utc.wDay = d as u16;
        utc.wHour = h as u16;
        utc.wMinute = min as u16;
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0 {
            return t;
        }
        stamp(local.wYear as i64, local.wMonth as i64, local.wDay as i64, local.wHour as i64, local.wMinute as i64)
    }
}

/// The downloaded calendar: parsed and shown in the tabs. An answer for a link that was changed meanwhile is dropped.
unsafe fn ics_arrived(st: &mut State, url: &str, text: Option<String>) {
    if url != st.app.prefs().ics_url {
        return;
    }
    let mut t: SYSTEMTIME = std::mem::zeroed();
    GetLocalTime(&mut t);
    let today = days_from_civil(t.wYear as i64, t.wMonth as i64, t.wDay as i64);
    let events = text.filter(|t| t.contains("BEGIN:VCALENDAR")).map(|t| ics::parse(&t, today, &utc_to_local));
    if events.is_none() {
        st.ics_due = Some(Instant::now() + ICS_RETRY);
    }
    st.app.ics_loaded(events);
}

/// A program has the whole screen (a game, a film, a presentation).
pub(super) unsafe fn full_screen() -> bool {
    let mut state: QUERY_USER_NOTIFICATION_STATE = 0;
    SHQueryUserNotificationState(&mut state) == 0 && (state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
}

/// The island gets out of the way of a full screen game, film or presentation (and comes back).
unsafe fn check_full_screen(st: &mut State) {
    let full = st.app.prefs().hide_full && full_screen();
    if full != st.hidden && st.shown {
        st.hidden = full;
        if full {
            st.app.collapse();
            ShowWindow(st.hwnd, SW_HIDE);
        } else {
            ShowWindow(st.hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// A button of the screen of the shelf, after the island has closed.
unsafe fn screen_action(st: &mut State, act: ScreenAct) {
    match act {
        ScreenAct::Shot => screenshot(st),
        ScreenAct::Area => screen::chord(&screen::AREA),
        ScreenAct::Record => screen::chord(&screen::RECORD),
    }
}

/// The whole screen without the island: to the clipboard at once, to a file a moment later.
unsafe fn screenshot(st: &mut State) {
    let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let for_good = st.cure >= 2;
    let excluded = for_good || SetWindowDisplayAffinity(st.hwnd, HIDDEN_FROM_CAPTURE) != 0;
    // the side drawer is not in the picture either
    if let Some(s) = &st.side {
        s.keep_out_of_capture(true);
    }
    if excluded {
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
    } else {
        // older Windows: the window is away for a blink
        ShowWindow(st.hwnd, SW_HIDE);
        std::thread::sleep(Duration::from_millis(140));
    }
    let picture = capture(st.hwnd, 0, 0, w, h, true);
    if let Some(s) = &st.side {
        s.keep_out_of_capture(false);
    }
    if !excluded && st.shown && !st.hidden {
        ShowWindow(st.hwnd, SW_SHOWNOACTIVATE);
    } else if excluded && !for_good {
        SetWindowDisplayAffinity(st.hwnd, 0);
    }
    match picture {
        Some(bgra) => {
            let on_clipboard = screen::to_clipboard(st.hwnd, &bgra, w as usize, h as usize);
            screen::save(st.hwnd as isize, WM_MEDIA, st.tx_media.clone(), bgra, w as u32, h as u32, on_clipboard);
        }
        None => {
            log("screenshot: the screen grab failed");
            st.app.screenshot_done(None, false);
        }
    }
}

/// Whatever the interface wants from Windows: commands for the player, the screen grab, the timer.
unsafe fn after(st: &mut State) {
    for r in st.app.take_requests() {
        match r {
            Request::Autostart(on) => {
                set_autostart(on);
                st.app.set_autostart(autostart_enabled());
            }
            Request::Hotkey => register_hotkey(st),
            Request::HideFull => check_full_screen(st),
            Request::Ics => request_ics(st),
            Request::Backup => {
                PostMessageW(st.hwnd, WM_ASKED, ASK_BACKUP, 0);
            }
            Request::Restore => {
                PostMessageW(st.hwnd, WM_ASKED, ASK_RESTORE, 0);
            }
            Request::Quit => {
                PostMessageW(st.hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
    // the tab "Ещё": its switches go into the settings file
    if let Some(pairs) = st.app.take_more_save() {
        for (name, value) in pairs {
            super::save_setting(name, &value);
        }
    }
    for c in st.app.take_commands() {
        let _ = st.tx_cmd.send(c);
    }
    if let Some(r) = st.app.take_lyrics_request() {
        let _ = st.tx_lyr.send(r);
    }
    if let Some(on) = st.app.take_lyrics_setting() {
        super::save_setting("lyrics", if on { "1" } else { "0" });
    }
    for c in st.app.take_mix_commands() {
        let _ = st.tx_mix.send(c);
    }
    // the tab "Система" is open: the sampler reads the system (otherwise it sleeps)
    sys::ON.store(st.app.sys_wanted(), Ordering::Release);
    // the tab "Звук" is open: the mixer lists the programs that make sound
    mixer::ON.store(st.app.sound_wanted(), Ordering::Release);
    // the tab "Дела": the keyboard, the files, the clipboard, the sound of a reminder
    let want = st.app.keyboard_wanted();
    if want && !st.kbd {
        keyboard_grab(st);
    } else if !want && st.kbd {
        keyboard_release(st);
    }
    if let Some((todos, events)) = st.app.take_todo_save() {
        super::save_file("todos.txt", &todos);
        super::save_file("events.txt", &events);
    }
    if let Some(p) = st.app.take_pins_save() {
        super::save_file("pins.txt", &p);
    }
    // the tab "Сайты": the list file, the site to open, the pictures of the sites, the button "Из буфера"
    if let Some(t) = st.app.take_sites_save() {
        super::save_file("sites.txt", &t);
    }
    if let Some(u) = st.app.take_open_url() {
        open_url(&u);
    }
    for h in st.app.take_icon_requests() {
        let _ = st.tx_icon.send(h);
    }
    // the tab "Полка": its list, the file to open or to drag away, the pictures of the files, the buttons of the screen
    if let Some(t) = st.app.take_shelf_save() {
        super::save_file("shelf.txt", &t);
    }
    if let Some(p) = st.app.take_open_path() {
        shelf::open(p);
    }
    for p in st.app.take_pic_requests() {
        let _ = st.tx_pic.send(p);
    }
    if let Some(a) = st.app.take_screen_request() {
        st.screen_act = Some(a);
        // the island is out of the way first
        let wait = match a {
            ScreenAct::Shot => 520,
            ScreenAct::Area => 650,
            ScreenAct::Record => 550,
        };
        SetTimer(st.hwnd, TIMER_SCREEN, wait, None);
    }
    if let Some(p) = st.app.take_drag_out() {
        st.drag_out = Some(p);
        PostMessageW(st.hwnd, WM_DRAG_OUT, 0, 0);
    }
    // the tab "Погода": the file of cities and the questions for the internet
    if let Some(t) = st.app.take_cities_save() {
        super::save_file("cities.txt", &t);
    }
    // the tab "Вид": the look goes into the settings file
    if let Some(pairs) = st.app.take_look_save() {
        for (name, value) in pairs {
            super::save_setting(name, &value);
        }
    }
    if let Some(r) = st.app.take_weather_request() {
        let _ = st.tx_wx.send(r);
    }
    if let Some(r) = st.app.take_city_request() {
        let _ = st.tx_city.send(r);
    }
    if st.app.take_paste_request() {
        let t = clipboard_get(st.hwnd, 10_000);
        st.app.paste_text(t.as_deref());
    }
    if let Some(text) = st.app.take_clipboard() {
        clipboard_set(st.hwnd, &text);
    }
    if let Some(now) = st.app.take_beep() {
        MessageBeep(if now { MB_ICONEXCLAMATION } else { MB_ICONASTERISK });
    }
    // the screen under the island: where to watch it (nowhere while the island is hidden, and not while the panel springs
    // open or shut: it does so over the picture it has)
    if let Some(g) = &st.live {
        let area = if st.hidden || st.app.springing() { None } else { st.app.live_area() };
        g.watch(magnifier::ISLAND, area, st.app.live_pace());
    }
    if let Some(req) = st.app.take_backdrop_request() {
        // keep the island above everything else, then look at what is behind it
        SetWindowPos(st.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        // the live picture of where the panel opens opens it at once
        let pace = st.app.live_pace();
        let grabbed = match (&st.live, st.app.live_area()) {
            (Some(g), Some(area)) => g.grab_now(magnifier::ISLAND, area, pace, Duration::from_millis(120)),
            _ => None,
        };
        // (not a black one: should the magnifier hand it out in spite of everything, the screen is grabbed without it)
        if let Some(pic) = grabbed.filter(|p| !p.blank()) {
            if clean(st, &pic) {
                st.app.provide_live(pic);
            }
        }
        // without it, one still picture as before
        if st.app.phase() == Phase::Wait {
            match capture(st.hwnd, req.x, req.y, req.w, req.h, st.cure >= 2) {
                Some(raw) => st.app.provide_backdrop(&raw, req.w as usize, req.h as usize),
                None => {
                    log("screen grab failed: the panel opens without glass");
                    st.app.backdrop_failed()
                }
            }
        }
        st.last = Instant::now();
    }
    // the side drawer wears the colour of the island, and asks for things of its own
    if let Some(s) = &mut st.side {
        s.d.set_pill(st.app.drawer_look());
        if s.after(st.live.as_ref(), st.hwnd, &st.tx_media) {
            PostMessageW(st.hwnd, WM_ASKED, ASK_SIDE, 0);
        }
    }
    schedule(st);
}

fn start_anim(st: &mut State) {
    st.anim_start = Some(Instant::now());
    st.anim_frames = 0;
    st.anim_present_ms = 0.0;
    let _ = st.app.take_stats();
}

/// Writes how the animation went (frames per second and where the time was spent) to the log.
fn end_anim(st: &mut State) {
    if let Some(t0) = st.anim_start.take() {
        if st.anim_frames >= 12 {
            let secs = t0.elapsed().as_secs_f32().max(0.001);
            let stt = st.app.take_stats();
            let n = stt.frames.max(1) as f32;
            let fr = st.anim_frames as f32;
            log(&format!(
                "animation: {} frames in {:.0} ms = {:.0} fps | draw {:.1} ms (body {:.1}, rim {:.1}, shadow {:.1}) worst {:.0} | present {:.1} ms | panel {}x {:.1} ms | scale {:.2}",
                st.anim_frames,
                secs * 1000.0,
                fr / secs,
                (stt.build_ms + stt.rim_ms) / n,
                stt.build_ms / n,
                stt.rim_ms / n,
                stt.shadow_ms / n,
                stt.max_ms,
                st.anim_present_ms / fr,
                stt.panel_builds,
                stt.panel_ms / stt.panel_builds.max(1) as f32,
                st.scale
            ));
        }
    }
}

unsafe fn schedule(st: &mut State) {
    // the panel or the drawer is open: clicks elsewhere and Esc are looked for
    let watch = (!st.hidden && matches!(st.app.phase(), Phase::Opening | Phase::Open)) || st.side.as_ref().is_some_and(|s| s.visible() && s.d.is_open());
    if watch != st.watching {
        if watch {
            SetTimer(st.hwnd, TIMER_WATCH, 10, None);
        } else {
            KillTimer(st.hwnd, TIMER_WATCH);
        }
        st.watching = watch;
    }
    // while the island is hidden (a game or a film on the whole screen) it moves on only slowly
    let island = st.app.next_tick_ms().map(|ms| if st.hidden { ms.max(100) } else { ms });
    let want = [island, st.side.as_ref().and_then(|s| s.next_tick())].into_iter().flatten().min();
    // what moves is drawn in step with the screen: the timer of Windows is too coarse for it (33 ms become 31 or 47)
    let paced = matches!(want, Some(ms) if ms <= 40) && st.pacer.is_some();
    st.slow = matches!(want, Some(ms) if ms >= 30);
    if paced {
        if st.timer_ms != PACED {
            if st.timer_ms > PACED {
                KillTimer(st.hwnd, TIMER_ID);
            }
            if st.timer_ms == 0 {
                st.last = Instant::now();
            }
            st.timer_ms = PACED;
            start_anim(st);
            PACE_PENDING.store(false, Ordering::Release);
            PACE_ON.store(true, Ordering::Release);
            if let Some(t) = &st.pacer {
                t.unpark();
            }
        }
        return;
    }
    if st.timer_ms == PACED {
        PACE_ON.store(false, Ordering::Release);
        end_anim(st);
        st.timer_ms = 0;
    }
    match want {
        Some(ms) => {
            // the timer of Windows is not finer than ~15.6 ms; 10 ms gives 64 frames per second
            let ms = if ms <= 16 { 10 } else { ms };
            if st.timer_ms != ms {
                if st.timer_ms == 0 {
                    st.last = Instant::now();
                }
                SetTimer(st.hwnd, TIMER_ID, ms, None);
                st.timer_ms = ms;
            }
        }
        None => {
            if st.timer_ms != 0 {
                KillTimer(st.hwnd, TIMER_ID);
                st.timer_ms = 0;
            }
        }
    }
}

unsafe fn frame(st: &mut State) {
    let now = Instant::now();
    let dt = (now - st.last).as_secs_f32();
    st.last = now;
    let changed = st.app.tick(dt, Some(cursor()));
    if changed || !st.shown {
        let f = st.app.render();
        let tp = Instant::now();
        present(st, &f);
        if st.anim_start.is_some() {
            st.anim_frames += 1;
            st.anim_present_ms += tp.elapsed().as_secs_f32() * 1000.0;
        }
    }
    if let Some(s) = &mut st.side {
        s.frame();
    }
    after(st);
}

/// The main mouse button and Esc as they are now, whoever has the mouse and the keyboard: the island never takes the focus,
/// so this is how it learns about a click elsewhere.
unsafe fn watch(st: &mut State) {
    // (the buttons of the mouse as they are: with swapped buttons the main one is the right one)
    let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
    let state = GetAsyncKeyState(button as i32) as u16;
    let esc = GetAsyncKeyState(VK_ESCAPE as i32) < 0;
    let (x, y) = cursor();
    // the lowest bit: pressed since the last look (a tap of a touchpad can be shorter than the step of the timer)
    // (one look for both: the bit is gone once it has been read)
    let (down, tapped) = (state & 0x8000 != 0, state & 1 != 0);
    if esc && st.kbd {
        st.esc_taken = true;
    } else if !esc {
        st.esc_taken = false;
    }
    let mut closed = st.app.watch_input(down, tapped, esc, x, y);
    if let Some(s) = st.side.as_mut().filter(|s| s.visible()) {
        closed |= s.d.watch_input(down, tapped, esc && !st.esc_taken, x, y);
    }
    if closed {
        after(st);
    }
}

/// Another "always on top" window may have been put over the island: it takes its place back. Not from a menu, and not
/// from a window over the whole screen (the overlay of the snipping tool, say), which is meant to cover everything.
unsafe fn keep_on_top(st: &mut State) {
    if st.shown && !st.hidden {
        stay_on_top(st.hwnd, st.app.top_point());
    }
}

/// `(x, y)` = a point of the window on the screen.
pub(super) unsafe fn stay_on_top(hwnd: HWND, (x, y): (i32, i32)) {
    let over = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
    if over.is_null() || over == hwnd {
        return;
    }
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(over, &mut r);
    let whole = r.left <= 0 && r.top <= 0 && r.right >= GetSystemMetrics(SM_CXSCREEN) && r.bottom >= GetSystemMetrics(SM_CYSCREEN);
    let topmost = GetWindowLongPtrW(over, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
    let mut class = [0u16; 16];
    let n = GetClassNameW(over, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
    let menu = String::from_utf16_lossy(&class[..n]) == "#32768";
    if !menu && !(whole && topmost) {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// The clock and the battery: asked about once a second (cheap), the interface wakes up only when something changed.
unsafe fn poll_system(st: &mut State) {
    let mut t: SYSTEMTIME = std::mem::zeroed();
    GetLocalTime(&mut t);
    check_full_screen(st);
    keep_on_top(st);
    if let Some(s) = &mut st.side {
        s.poll();
    }
    if st.ics_due.is_some_and(|t| Instant::now() >= t) {
        request_ics(st);
    }
    st.app.set_clock(Clock { hour: t.wHour as u8, minute: t.wMinute as u8, weekday: t.wDayOfWeek as u8, day: t.wDay as u8, month: t.wMonth as u8 });
    st.app.set_now(Now::new(t.wYear as i64, t.wMonth as i64, t.wDay as i64, t.wHour as i64, t.wMinute as i64, t.wSecond as i64));
    let mut p: SYSTEM_POWER_STATUS = std::mem::zeroed();
    if GetSystemPowerStatus(&mut p) != 0 {
        // BatteryFlag bit 128 = there is no battery; BatteryLifePercent 255 = unknown
        if p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100 {
            st.app.set_battery(Some(Battery { percent: p.BatteryLifePercent, charging: p.ACLineStatus == 1 }));
        } else {
            st.app.set_battery(None);
        }
    }
}

// ---------------------------------------------------------------------------------------------- keyboard and clipboard

/// A text box was clicked: the window becomes the active one so that it gets the keys. (Normally it never takes the focus.)
unsafe fn keyboard_grab(st: &mut State) {
    st.kbd = true;
    st.hi_surrogate = 0;
    let fg = GetForegroundWindow();
    st.prev_fg = if fg == st.hwnd { null_mut() } else { fg };
    let ex = GetWindowLongPtrW(st.hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(st.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
    SetForegroundWindow(st.hwnd);
    if GetForegroundWindow() != st.hwnd && !fg.is_null() {
        // Windows did not allow it: borrow the input queue of the program that is in front for a moment
        let cur = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(fg, null_mut());
        if other != 0 && other != cur {
            AttachThreadInput(cur, other, 1);
            SetForegroundWindow(st.hwnd);
            AttachThreadInput(cur, other, 0);
        }
    }
    SetFocus(st.hwnd);
}

/// The text box is done: the window does not take the focus any more, and the keyboard goes back to the program that had it
/// (but only if the user did not click into another one meanwhile).
unsafe fn keyboard_release(st: &mut State) {
    st.kbd = false;
    let mine = GetForegroundWindow() == st.hwnd;
    let ex = GetWindowLongPtrW(st.hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(st.hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
    if mine && !st.prev_fg.is_null() && IsWindow(st.prev_fg) != 0 {
        SetForegroundWindow(st.prev_fg);
    }
    st.prev_fg = null_mut();
}

/// CF_UNICODETEXT
const CF_TEXT_W: u32 = 13;

/// The text on the clipboard (at most `cap` UTF-16 units). None = no text, or another program has the clipboard open.
unsafe fn clipboard_get(hwnd: HWND, cap: usize) -> Option<String> {
    if OpenClipboard(hwnd) == 0 {
        return None;
    }
    let mut out = None;
    let h = GetClipboardData(CF_TEXT_W);
    if !h.is_null() {
        let p = GlobalLock(h) as *const u16;
        if !p.is_null() {
            // the block is not trusted to end with a zero: never read past its size
            let room = (GlobalSize(h) / 2).min(cap);
            let mut n = 0;
            while n < room && *p.add(n) != 0 {
                n += 1;
            }
            out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
            GlobalUnlock(h);
        }
    }
    CloseClipboard();
    out
}

/// A program (a password manager, say) asked that what it put on the clipboard is not recorded anywhere.
unsafe fn clipboard_hidden() -> bool {
    let f = RegisterClipboardFormatW(w("ExcludeClipboardContentFromMonitorProcessing").as_ptr());
    f != 0 && IsClipboardFormatAvailable(f) != 0
}

/// The clipboard changed: the text on it goes to the history of the "Буфер" tab. A picture or files are not recorded. When
/// another program still has the clipboard open, it is read again after 40 ms (up to four times).
unsafe fn read_clip(st: &mut State) {
    KillTimer(st.hwnd, TIMER_CLIP);
    if IsClipboardFormatAvailable(CF_TEXT_W) == 0 || clipboard_hidden() {
        st.clip_tries = 0;
        return;
    }
    match clipboard_get(st.hwnd, 40_000) {
        Some(t) => {
            st.clip_tries = 0;
            st.app.clipboard_changed(&t);
        }
        None if st.clip_tries < 4 => {
            st.clip_tries += 1;
            SetTimer(st.hwnd, TIMER_CLIP, 40, None);
        }
        None => st.clip_tries = 0,
    }
}

/// A site was clicked: the browser of the user opens it (only http and https addresses get here).
unsafe fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    let r = ShellExecuteW(null_mut(), w("open").as_ptr(), w(url).as_ptr(), null(), null(), SW_SHOWNORMAL);
    if (r as isize) <= 32 {
        log(&format!("open site: ShellExecute failed ({}) for {}", r as isize, url));
    }
}

unsafe fn clipboard_set(hwnd: HWND, text: &str) {
    let data: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = data.len() * 2;
    let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if h.is_null() {
        return;
    }
    let p = GlobalLock(h) as *mut u16;
    if p.is_null() {
        GlobalFree(h);
        return;
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
    GlobalUnlock(h);
    if OpenClipboard(hwnd) == 0 {
        GlobalFree(h);
        return;
    }
    EmptyClipboard();
    // the clipboard owns the memory after this
    if SetClipboardData(CF_TEXT_W, h).is_null() {
        GlobalFree(h);
    }
    CloseClipboard();
}

fn key_down(st: &mut State, vk: u32) -> bool {
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    let mods = Mods { shift, ctrl };
    let key = match vk as u16 {
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        0x41 if ctrl => Key::SelectAll,
        0x43 if ctrl => Key::Copy,
        0x58 if ctrl => Key::Cut,
        0x56 if ctrl => {
            if let Some(t) = unsafe { clipboard_get(st.hwnd, 10_000) } {
                st.app.text_input(&t);
            }
            return true;
        }
        _ => return false,
    };
    st.app.key_down(key, mods);
    true
}

unsafe fn drain_media(st: &mut State) {
    while let Ok(m) = st.rx.try_recv() {
        match m {
            MediaMsg::State(s) => st.app.set_media(s),
            MediaMsg::Cover(c) => st.app.set_cover(c),
            MediaMsg::NetCover(title, artist, c) => st.app.set_net_cover(&title, &artist, c),
            MediaMsg::Volume(v, m) => st.app.set_volume(v, m),
            MediaMsg::Lyrics(r) => st.app.set_lyrics(r),
            MediaMsg::Sys(r) => st.app.set_sys(r),
            MediaMsg::Mix(r) => st.app.set_mix(r),
            MediaMsg::Favicon(h, img) => st.app.set_icon(&h, img),
            MediaMsg::Weather(r) => st.app.weather_result(r),
            MediaMsg::Cities(r) => st.app.cities_result(r),
            MediaMsg::Ics(url, text) => ics_arrived(st, &url, text),
            MediaMsg::ShelfPic(path, pic) => st.app.set_file_pic(&path, pic),
            MediaMsg::Shot(file, on_clipboard) => st.app.screenshot_done(file.as_deref(), on_clipboard),
            MediaMsg::SideIcon(path, pic) => {
                if let Some(s) = &mut st.side {
                    s.d.set_icon(&path, pic);
                }
            }
            MediaMsg::SideLaunched(i, ok) => {
                if let Some(s) = &mut st.side {
                    s.d.launched(i, ok);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- window procedure

struct ReleasePacer;

impl Drop for ReleasePacer {
    fn drop(&mut self) {
        PACE_PENDING.store(false, Ordering::Release);
    }
}

/// Deals with what the mouse and the keyboard did. Windows hands out posted messages first, so while frames follow one
/// another a click would wait until the movement is over: this is called before each of them.
unsafe fn input_first() {
    let mut m: MSG = std::mem::zeroed();
    for _ in 0..16 {
        if PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE | PM_QS_INPUT) == 0 {
            break;
        }
        if m.message == WM_QUIT {
            PostQuitMessage(m.wParam as i32);
            break;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // The pacer is released when this frame is done (or cannot be drawn right now), not before: the next one is asked
    // for only then, so frames start in step with the screen and the queue has room for other messages in between.
    // (an `if`, not `then_some`: that would make the guard for every message and drop it, releasing the pacer, at once)
    let _release = if msg == WM_FRAME { Some(ReleasePacer) } else { None };
    if msg == WM_LIVE {
        // and the magnifier: the next picture may be announced again
        magnifier::POSTED[magnifier::ISLAND].store(false, Ordering::Release);
    }
    if msg == WM_SIDE_LIVE {
        magnifier::POSTED[magnifier::SIDE].store(false, Ordering::Release);
    }
    if msg == WM_DESTROY {
        let mut side = None;
        with_state(|st| side = st.side.as_ref().map(|s| s.hwnd));
        if let Some(s) = side {
            DestroyWindow(s);
        }
        shelf::unregister(hwnd);
        tray_remove(hwnd);
        RemoveClipboardFormatListener(hwnd);
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_ASKED {
        if !DIALOG.swap(true, Ordering::AcqRel) {
            ask(hwnd, wp);
            DIALOG.store(false, Ordering::Release);
        }
        return 0;
    }
    if msg == WM_DRAG_OUT {
        drag_out(hwnd);
        return 0;
    }
    // the menu of the tray icon runs its own message loop: it must not happen while the state is borrowed
    if msg == WM_TRAY {
        let ev = (lp & 0xFFFF) as u32;
        if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
            // the panel as it is now: a click on an item of the menu is outside it and closes it
            let mut open = false;
            let (mut side_menu, mut side_open) = (null_mut(), false);
            with_state(|st| {
                open = matches!(st.app.phase(), Phase::Wait | Phase::Opening | Phase::Open);
                if let Some(s) = &st.side {
                    side_menu = s.menu();
                    side_open = s.d.is_open();
                }
            });
            let cmd = tray_menu(hwnd, side_menu);
            if cmd == CMD_EXIT {
                DestroyWindow(hwnd);
                return 0;
            }
            if cmd == CMD_LOGS {
                open_logs();
            }
            with_state(|st| match cmd {
                CMD_AUTOSTART => {
                    set_autostart(!autostart_enabled());
                    st.app.set_autostart(autostart_enabled());
                    after(st);
                }
                CMD_OPEN if !st.hidden => {
                    if open {
                        st.app.collapse();
                    } else {
                        st.app.show();
                    }
                    after(st);
                }
                c if drawer::is_command(c) => {
                    if let Some(s) = &mut st.side {
                        s.command(c, side_open);
                    }
                    after(st);
                }
                _ => {}
            });
        } else if ev == WM_LBUTTONDOWN {
            // what the click finds: by the time the button is up the click outside may already have closed the panel
            with_state(|st| st.tray_was_open = matches!(st.app.phase(), Phase::Wait | Phase::Opening | Phase::Open));
        } else if ev == WM_LBUTTONUP {
            with_state(|st| {
                if st.hidden {
                    return;
                }
                if st.tray_was_open {
                    st.app.collapse();
                } else {
                    st.app.show();
                }
                after(st);
            });
        }
        return 0;
    }
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ST.with(|c| match c.try_borrow_mut() {
            Ok(mut b) => match b.as_mut() {
                Some(st) => handle(st, hwnd, msg, wp, lp),
                None => None,
            },
            Err(_) => None,
        })
    }))
    .unwrap_or(None);
    match handled {
        Some(r) => r,
        None => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn with_state(f: impl FnOnce(&mut State)) {
    ST.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            if let Some(st) = b.as_mut() {
                f(st);
            }
        }
    });
}

/// Drags a file of the shelf away. The drag has a message loop of its own: the island goes on moving under it.
unsafe fn drag_out(hwnd: HWND) {
    let mut path = None;
    with_state(|st| path = st.drag_out.take());
    let Some(path) = path else { return };
    // the drag takes the mouse over
    ReleaseCapture();
    let taken = shelf::drag_out(hwnd, &path);
    with_state(|st| {
        // no mouse message came meanwhile: the pointer is looked up
        st.tracking = false;
        st.app.dragged_out(taken);
        let (x, y) = cursor();
        if WindowFromPoint(POINT { x, y }) == st.hwnd {
            st.app.pointer_move(x, y);
        } else {
            st.app.pointer_leave();
        }
        after(st);
    });
}

/// The window of the side drawer: its mouse; everything else goes through the island.
unsafe extern "system" fn side_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        shelf::unregister(hwnd);
        return 0;
    }
    if msg == WM_MOUSEACTIVATE {
        return MA_NOACTIVATE as LRESULT;
    }
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut handled = false;
        with_state(|st| {
            let Some(s) = st.side.as_mut() else { return };
            if msg == WM_SETCURSOR {
                s.set_cursor();
                handled = true;
            } else if s.mouse(msg) {
                handled = true;
                after(st);
            }
        });
        handled
    }))
    .unwrap_or(false);
    if handled {
        // (WM_SETCURSOR wants "true" for "done")
        LRESULT::from(msg == WM_SETCURSOR)
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Another program drags files or a link over the side drawer: it opens.
fn on_side_drag(d: shelf::Drag) {
    if let shelf::Drag::Over(..) = d {
        with_state(|st| unsafe {
            if let Some(s) = st.side.as_mut().filter(|s| s.visible()) {
                s.d.drag_over();
                after(st);
            }
        });
    }
}

/// "+" of the side drawer: the dialog has a message loop of its own, the drawer stays open under it.
unsafe fn side_dialog(owner: HWND) {
    with_state(|st| {
        if let Some(s) = &mut st.side {
            s.d.set_busy(true);
        }
    });
    let files = drawer::pick_files(owner);
    with_state(|st| {
        if let Some(s) = &mut st.side {
            s.d.set_busy(false);
            s.d.add(&files, |p| std::path::Path::new(p).exists());
        }
        after(st);
    });
}

/// Another program drags files over the island.
fn on_drag(d: shelf::Drag) {
    with_state(|st| unsafe {
        match d {
            shelf::Drag::Over(x, y) => st.app.drag_over(x, y),
            shelf::Drag::Leave => st.app.drag_leave(),
        }
        after(st);
    });
}

unsafe fn handle(st: &mut State, hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_MOUSEACTIVATE => Some(MA_NOACTIVATE as LRESULT),
        WM_KEYDOWN if st.kbd => {
            if wp as u32 == VK_ESCAPE as u32 {
                st.esc_taken = true;
            }
            let used = key_down(st, wp as u32);
            after(st);
            if used {
                Some(0)
            } else {
                None
            }
        }
        WM_CHAR if st.kbd => {
            // letters, digits, punctuation: Windows has already applied the keyboard layout (Cyrillic too)
            let u = wp as u16;
            if (0xD800..0xDC00).contains(&u) {
                st.hi_surrogate = u;
            } else {
                let ch = if (0xDC00..0xE000).contains(&u) {
                    let hi = std::mem::take(&mut st.hi_surrogate);
                    char::decode_utf16([hi, u]).next().and_then(|r| r.ok())
                } else {
                    st.hi_surrogate = 0;
                    char::from_u32(u as u32)
                };
                if let Some(c) = ch {
                    if !c.is_control() {
                        st.app.text_input(&c.to_string());
                        after(st);
                    }
                }
            }
            Some(0)
        }
        WM_KILLFOCUS if st.kbd => {
            // the user clicked into another program: the text box lets go
            st.app.keyboard_lost();
            after(st);
            None
        }
        WM_MOUSEMOVE => {
            if !st.tracking {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                st.tracking = true;
            }
            let (x, y) = message_pos();
            st.app.pointer_move(x, y);
            after(st);
            Some(0)
        }
        WM_MOUSELEAVE => {
            st.tracking = false;
            st.app.pointer_leave();
            after(st);
            Some(0)
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let (x, y) = message_pos();
            st.app.pointer_down(x, y);
            after(st);
            Some(0)
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let (x, y) = message_pos();
            st.app.pointer_up(x, y);
            after(st);
            Some(0)
        }
        WM_DISPLAYCHANGE => {
            st.app.set_screen((0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)));
            if let Some(s) = &mut st.side {
                s.poll();
            }
            frame(st);
            Some(0)
        }
        WM_HOTKEY => {
            // not while the island is hidden over a game
            if !st.hidden && !(st.app.phase() == Phase::Wait) {
                st.app.toggle();
                after(st);
            }
            Some(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16 as f32 / 120.0;
            st.app.wheel(delta);
            after(st);
            Some(0)
        }
        WM_FRAME => {
            // a screen of 144 Hz need not draw the equalizer 144 times a second
            if st.timer_ms == PACED && !(st.slow && st.last.elapsed() < Duration::from_millis(13)) {
                frame(st);
            }
            Some(0)
        }
        WM_SIDE_LIVE => {
            if let Some(pic) = st.live.as_ref().and_then(|g| g.take(magnifier::SIDE)) {
                if st.side.as_mut().is_some_and(|s| s.picture(st.live.as_ref(), pic)) && st.timer_ms != PACED {
                    frame(st);
                }
            }
            Some(0)
        }
        WM_LIVE => {
            if let Some(pic) = st.live.as_ref().and_then(|g| g.take(magnifier::ISLAND)) {
                if clean(st, &pic) {
                    st.app.provide_live(pic);
                    // while frames are paced by the screen the next one shows it
                    if st.timer_ms != PACED {
                        frame(st);
                    }
                }
            }
            Some(0)
        }
        WM_DROPPED => {
            for files in shelf::take_dropped(st.hwnd) {
                st.app.drop_files(&files);
            }
            after(st);
            Some(0)
        }
        WM_SIDE_DROPPED => {
            if let Some(s) = &mut st.side {
                for files in shelf::take_dropped(s.hwnd) {
                    s.d.add(&files, |p| std::path::Path::new(p).exists());
                }
            }
            after(st);
            Some(0)
        }
        WM_TIMER => {
            if wp == TIMER_SCREEN {
                KillTimer(st.hwnd, TIMER_SCREEN);
                if let Some(act) = st.screen_act.take() {
                    screen_action(st, act);
                    after(st);
                }
            } else if wp == TIMER_ID {
                frame(st);
            } else if wp == TIMER_WATCH {
                watch(st);
            } else if wp == TIMER_SLOW {
                poll_system(st);
                after(st);
            } else if wp == TIMER_CLIP {
                read_clip(st);
                after(st);
            }
            Some(0)
        }
        WM_CLIPBOARDUPDATE => {
            st.clip_tries = 0;
            read_clip(st);
            after(st);
            Some(0)
        }
        WM_MEDIA => {
            drain_media(st);
            after(st);
            Some(0)
        }
        _ => {
            if msg == taskbar_created() {
                tray_add(hwnd);
                return Some(0);
            }
            None
        }
    }
}

fn taskbar_created() -> u32 {
    thread_local! { static M: u32 = unsafe { RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) }; }
    M.with(|m| *m)
}

// ---------------------------------------------------------------------------------------------- tray icon

fn make_icon() -> HICON {
    use tiny_skia::*;
    unsafe {
        let n = 32u32;
        if let Some(mut pm) = Pixmap::new(n, n) {
            let mut p = PathBuilder::new();
            let (x, y, wd, ht, r) = (1.5f32, 9.5f32, 29.0f32, 13.0f32, 6.5f32);
            let k = r * 0.4477;
            p.move_to(x + r, y);
            p.line_to(x + wd - r, y);
            p.cubic_to(x + wd - k, y, x + wd, y + k, x + wd, y + r);
            p.line_to(x + wd, y + ht - r);
            p.cubic_to(x + wd, y + ht - k, x + wd - k, y + ht, x + wd - r, y + ht);
            p.line_to(x + r, y + ht);
            p.cubic_to(x + k, y + ht, x, y + ht - k, x, y + ht - r);
            p.line_to(x, y + r);
            p.cubic_to(x, y + k, x + k, y, x + r, y);
            p.close();
            if let Some(path) = p.finish() {
                let mut paint = Paint::default();
                paint.anti_alias = true;
                paint.set_color_rgba8(245, 245, 250, 255);
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                paint.set_color_rgba8(28, 28, 36, 255);
                let st = Stroke { width: 1.8, ..Stroke::default() };
                pm.stroke_path(&path, &paint, &st, Transform::identity(), None);
            }
            if let Some(dot) = PathBuilder::from_circle(23.0, 16.0, 3.2) {
                let mut paint = Paint::default();
                paint.anti_alias = true;
                paint.set_color_rgba8(28, 28, 36, 255);
                pm.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
            }
            // premultiplied RGBA -> straight BGRA
            let mut bgra = vec![0u8; (n * n * 4) as usize];
            for (d, s) in bgra.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                let a = s[3] as u32;
                let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
                d[0] = un(s[2]);
                d[1] = un(s[1]);
                d[2] = un(s[0]);
                d[3] = s[3];
            }
            let color = CreateBitmap(n as i32, n as i32, 1, 32, bgra.as_ptr() as *const _);
            let mask = CreateBitmap(n as i32, n as i32, 1, 1, null());
            if !color.is_null() && !mask.is_null() {
                let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
                let icon = CreateIconIndirect(&info);
                DeleteObject(color as _);
                DeleteObject(mask as _);
                if !icon.is_null() {
                    return icon;
                }
            }
        }
        LoadIconW(null_mut(), IDI_APPLICATION)
    }
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = std::mem::zeroed();
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

unsafe fn tray_add(hwnd: HWND) {
    let mut d = tray_data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = make_icon();
    for (i, c) in "Dynamic Island".encode_utf16().enumerate() {
        d.szTip[i] = c;
    }
    Shell_NotifyIconW(NIM_ADD, &d);
}

unsafe fn tray_remove(hwnd: HWND) {
    let d = tray_data(hwnd);
    Shell_NotifyIconW(NIM_DELETE, &d);
}

/// `side` = the part of the side drawer (may be null); it is destroyed with the menu.
unsafe fn tray_menu(hwnd: HWND, side: HMENU) -> usize {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return 0;
    }
    AppendMenuW(menu, MF_STRING, CMD_OPEN, w("Развернуть / свернуть").as_ptr());
    if !side.is_null() {
        AppendMenuW(menu, MF_POPUP, side as usize, w("Шторка").as_ptr());
    }
    let flags = if autostart_enabled() { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(menu, flags, CMD_AUTOSTART, w("Запускать вместе с Windows").as_ptr());
    AppendMenuW(menu, MF_STRING, CMD_LOGS, w("Открыть папку с логами").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, CMD_EXIT, w("Выход").as_ptr());
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, p.x, p.y, 0, hwnd, null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    cmd as usize
}

/// The folder with the log (and the files of the user) in the Explorer.
fn open_logs() {
    if let Ok(d) = std::env::var("LOCALAPPDATA") {
        let dir = std::path::PathBuf::from(d).join("DynamicIslandRs");
        let _ = std::fs::create_dir_all(&dir);
        shelf::open(dir.to_string_lossy().into_owned());
    }
}

// ---------------------------------------------------------------------------------------------- autostart

unsafe fn exe_path() -> String {
    let mut buf = [0u16; 1024];
    let n = GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

pub(super) fn autostart_enabled() -> bool {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return false;
        }
        let r = RegQueryValueExW(key, w(RUN_NAME).as_ptr(), null(), null_mut(), null_mut(), null_mut());
        RegCloseKey(key);
        r == 0
    }
}

fn set_autostart(on: bool) {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return;
        }
        if on {
            let v = w(&format!("\"{}\"", exe_path()));
            RegSetValueExW(key, w(RUN_NAME).as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        } else {
            RegDeleteValueW(key, w(RUN_NAME).as_ptr());
        }
        RegCloseKey(key);
    }
}

// ---------------------------------------------------------------------------------------------- settings to a file

/// The settings as they are in the data folder now.
fn settings_files() -> Vec<(String, String)> {
    backup::FILES.iter().filter_map(|n| super::load_file_opt(n).map(|t| (n.to_string(), t))).collect()
}

unsafe fn say(hwnd: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    MessageBoxW(hwnd, w(text).as_ptr(), w("Dynamic Island").as_ptr(), flags)
}

/// The window "save as" or "open" of Windows. None = the user closed it.
unsafe fn file_dialog(hwnd: HWND, save: bool, title: &str, name: &str) -> Option<std::path::PathBuf> {
    let filter = w("Настройки островка (*.json)\0*.json\0Все файлы\0*.*\0");
    let title = w(title);
    let ext = w("json");
    let mut buf = vec![0u16; 2048];
    for (d, c) in buf.iter_mut().zip(name.encode_utf16()) {
        *d = c;
    }
    let mut o: OPENFILENAMEW = std::mem::zeroed();
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    o.hwndOwner = hwnd;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.lpstrTitle = title.as_ptr();
    o.lpstrDefExt = ext.as_ptr();
    o.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST };
    let ok = if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

unsafe fn save_backup(hwnd: HWND) {
    let mut t: SYSTEMTIME = std::mem::zeroed();
    GetLocalTime(&mut t);
    let name = format!("island-settings-{:04}-{:02}-{:02}.json", t.wYear, t.wMonth, t.wDay);
    let Some(path) = file_dialog(hwnd, true, "Куда сохранить настройки островка", &name) else { return };
    let files = settings_files();
    let secrets = backup::has_secrets(&files)
        && say(
            hwnd,
            "Сохранить в файл закреплённые записи буфера обмена и ссылку на календарь?\r\n\r\nВ файле они лежат открытым текстом, а папка «Документы» часто синхронизируется с облаком. Лучше нажать «Нет».",
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES;
    match std::fs::write(&path, backup::pack(&files, secrets)) {
        Ok(()) => say(hwnd, &format!("Настройки сохранены:\r\n{}", path.display()), MB_OK | MB_ICONINFORMATION),
        Err(e) => say(hwnd, &format!("Не получилось сохранить файл: {}", e), MB_OK | MB_ICONERROR),
    };
}

/// Reads a backup over the current settings and restarts the island.
unsafe fn load_backup(hwnd: HWND) {
    let Some(path) = file_dialog(hwnd, false, "Какой файл настроек загрузить", "") else { return };
    let read = std::fs::metadata(&path)
        .ok()
        .filter(|m| m.len() <= backup::MAX_SIZE)
        .and_then(|_| std::fs::read_to_string(&path).ok())
        .ok_or("файл не читается или слишком большой")
        .and_then(|t| backup::unpack(&t));
    let files = match read {
        Ok(f) => f,
        Err(e) => {
            say(hwnd, &format!("Это не файл настроек островка: {}.", e), MB_OK | MB_ICONERROR);
            return;
        }
    };
    say(hwnd, "Настройки загружены. Островок перезапустится.", MB_OK | MB_ICONINFORMATION);
    // from here on no window of ours waits for the user: nothing can write the old settings over the new ones
    let current = settings_files();
    super::save_file("before-restore.json", &backup::pack(&current, true));
    let old_settings = current.iter().find(|f| f.0 == "settings.txt").map(|f| f.1.as_str()).unwrap_or("");
    for (name, text) in &files {
        if name == "settings.txt" {
            super::save_file(name, &backup::keep_secret(old_settings, text));
        } else {
            super::save_file(name, text);
        }
    }
    if let Err(e) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--restart").spawn()) {
        log(&format!("restart failed: {}", e));
    }
    DestroyWindow(hwnd);
}

/// The dialogs of "Настройки в файл". The island window is made the active one while they are open, so that they come to
/// the front; afterwards the program that was there gets the keyboard back.
unsafe fn ask(hwnd: HWND, what: usize) {
    let fg = GetForegroundWindow();
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
    SetForegroundWindow(hwnd);
    match what {
        ASK_BACKUP => save_backup(hwnd),
        ASK_RESTORE => load_backup(hwnd),
        ASK_SIDE => side_dialog(hwnd),
        _ => {}
    }
    // (after a restore the window is gone already)
    if IsWindow(hwnd) != 0 {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        if fg != hwnd && !fg.is_null() && IsWindow(fg) != 0 {
            SetForegroundWindow(fg);
        }
    }
}

// ---------------------------------------------------------------------------------------------- start

fn message(text: &str) {
    unsafe {
        MessageBoxW(null_mut(), w(text).as_ptr(), w("Dynamic Island").as_ptr(), MB_OK | MB_ICONERROR);
    }
}

pub fn run() {
    std::panic::set_hook(Box::new(|info| log(&format!("PANIC: {}", info))));
    unsafe {
        // only one island (after a restore the old one is still closing: wait for it)
        let restart = std::env::args().any(|a| a == "--restart");
        let mut tries = if restart { 50 } else { 0 };
        let mutex = loop {
            let m = CreateMutexW(null(), 0, w("Local\\DynamicIslandRs").as_ptr());
            if m.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
                break m;
            }
            CloseHandle(m);
            if tries == 0 {
                return;
            }
            tries -= 1;
            std::thread::sleep(Duration::from_millis(100));
        };
        // the dialogs, the shell and drag and drop want it
        OleInitialize(null());
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let fonts = match Fonts::system() {
            Some(f) => f,
            None => {
                message("Не найден шрифт Segoe UI в папке Windows\\Fonts.");
                return;
            }
        };
        let scale = (GetDpiForSystem() as f32 / 96.0).clamp(1.0, 4.0);
        let screen = (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));

        let hinst = GetModuleHandleW(null());
        let class = w("DynamicIslandRs");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            w("Dynamic Island").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            message("Не удалось создать окно.");
            return;
        }

        let (tx_media, rx_media) = channel::<MediaMsg>();
        let (tx_cmd, rx_cmd) = channel::<Cmd>();
        let (tx_mix, rx_mix) = channel::<MixCmd>();
        let (tx_lyr, rx_lyr) = channel::<LyrRequest>();
        let (tx_icon, rx_icon) = channel::<String>();
        net::spawn(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_lyr);
        net::spawn_icons(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_icon);
        let (tx_wx, rx_wx) = channel();
        let (tx_city, rx_city) = channel();
        net::spawn_weather(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_wx);
        net::spawn_cities(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_city);
        sys::spawn(hwnd as isize, WM_MEDIA, tx_media.clone());
        mixer::spawn(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_mix);
        let (tx_ics, rx_ics) = channel::<String>();
        net::spawn_ics(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_ics);
        let (tx_art, rx_art) = channel::<(String, String)>();
        net::spawn_covers(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_art);
        winrt::spawn(hwnd as isize, WM_MEDIA, tx_media.clone(), rx_cmd, tx_art);

        // the pacer: wakes the interface once per screen refresh, but only while something moves
        let hw = hwnd as isize;
        let pacer = std::thread::Builder::new()
            .name("pacer".into())
            .spawn(move || loop {
                while !PACE_ON.load(Ordering::Acquire) {
                    std::thread::park();
                }
                let hr = windows_sys::Win32::Graphics::Dwm::DwmFlush();
                if hr < 0 {
                    std::thread::sleep(Duration::from_millis(8));
                }
                if PACE_ON.load(Ordering::Acquire) && !PACE_PENDING.swap(true, Ordering::AcqRel) {
                    PostMessageW(hw as HWND, WM_FRAME, 0, 0);
                }
            })
            .ok()
            .map(|h| h.thread().clone());

        // the history of the clipboard: the window is told about every change
        if AddClipboardFormatListener(hwnd) == 0 {
            log("clipboard: the history cannot listen to the clipboard");
        }
        // the side drawer: a second window, and a second place the magnifier looks at
        let side = drawer::Side::start(hwnd, Some(side_proc), scale, tx_media.clone());
        let side_hwnd = side.as_ref().map_or(null_mut(), |s| s.hwnd);
        let live = magnifier::Grabber::spawn(hwnd as isize, [(hwnd as isize, WM_LIVE), (side_hwnd as isize, WM_SIDE_LIVE)]);
        let mut app = App::new(fonts, scale, screen);
        app.load_todo(&super::load_file("todos.txt"), &super::load_file("events.txt"));
        app.load_pins(&super::load_file("pins.txt"));
        app.load_sites(super::load_file_opt("sites.txt").as_deref());
        app.load_cities(super::load_file_opt("cities.txt").as_deref());
        app.load_shelf(super::load_file_opt("shelf.txt").as_deref());
        let (tx_pic, rx_pic) = channel::<String>();
        shelf::spawn_pictures(hwnd as isize, WM_MEDIA, scale, tx_media.clone(), rx_pic);
        app.set_lyrics_on(super::load_setting("lyrics").map(|v| v != "0").unwrap_or(true));
        app.load_look(super::load_setting);
        app.load_more(super::load_setting);
        app.set_autostart(autostart_enabled());
        ST.with(|c| {
            *c.borrow_mut() = Some(State { hwnd, app, rx: rx_media, tx_cmd, tx_mix, tx_lyr, tx_icon, tx_wx, tx_city, tx_ics, tx_pic, tx_media, screen_act: None, drag_out: None, ics_due: None, hidden: false, watching: false, tray_was_open: false, live, cure: 0, frame_at: (0, 0, 0, 0), slow: false, dib: Dib::new(), last: Instant::now(), timer_ms: 0, tracking: false, shown: false, scale, pacer, anim_start: None, anim_frames: 0, anim_present_ms: 0.0, kbd: false, prev_fg: null_mut(), hi_surrogate: 0, clip_tries: 0, side, esc_taken: false });
        });
        tray_add(hwnd);
        shelf::register(hwnd, hwnd, WM_DROPPED, on_drag, false);
        if !side_hwnd.is_null() {
            shelf::register(side_hwnd, hwnd, WM_SIDE_DROPPED, on_side_drag, true);
        }
        log(&format!("started v{}: dpi scale {}, screen {}x{}", env!("CARGO_PKG_VERSION"), scale, screen.2, screen.3));
        // the first picture
        ST.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                drain_media(st);
                poll_system(st);
                // what is on the clipboard now is the first entry of the history
                read_clip(st);
                register_hotkey(st);
                request_ics(st);
                frame(st);
            }
        });
        SetTimer(hwnd, TIMER_SLOW, 1000, None);

        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message == WM_FRAME {
                input_first();
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
}
