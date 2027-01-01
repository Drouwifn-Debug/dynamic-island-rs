//! The window of the side drawer: a second layered window on the thread of the island, run by the same message loop, the
//! same frames and the same magnifier. What it shows and does is in `dynamic_island::drawer`.

use super::magnifier::{self, Grabber};
use super::win::{autostart_enabled, capture, cursor, full_screen, message_pos, show_frame, stay_on_top, w, Dib, HIDDEN_FROM_CAPTURE, RUN_KEY, WM_MEDIA};
use super::{load_file_opt, load_setting, log, save_file, save_setting, shelf, MediaMsg};
use dynamic_island::drawer::{self as model, Drawer, Item, Opts};
use dynamic_island::liveglass::LivePic;
use dynamic_island::text::Fonts;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
/// the list of shortcuts, next to the settings
const LIST: &str = "drawer.txt";
/// how often a picture of the screen under the open drawer is wanted (ms)
const PACE: u32 = 16;

pub const CMD_TOGGLE: usize = 20;
const CMD_SHOW: usize = 21;
const CMD_UP: usize = 22;
const CMD_DOWN: usize = 23;
const CMD_AUTOCLOSE: usize = 24;
const CMD_SYNC: usize = 25;

/// Is this a command of the drawer's part of the tray menu?
pub fn is_command(cmd: usize) -> bool {
    (CMD_TOGGLE..=CMD_SYNC).contains(&cmd)
}

pub struct Side {
    pub hwnd: HWND,
    pub d: Drawer,
    /// switched on in the menu of the tray
    on: bool,
    /// out of the way of a full screen program
    hidden: bool,
    tracking: bool,
    /// what has been done so far about pictures with the drawer in them
    cure: u8,
    /// they stayed in them: still pictures from now on
    still: bool,
    /// nothing moved at the last look (the next step must not count the time since)
    idle: bool,
    shown: bool,
    /// where the frame on the screen is (its pixels are in `dib`)
    frame_at: (i32, i32, u32, u32),
    dib: Dib,
    last: Instant,
    tx_icon: Sender<String>,
    scale: f32,
}

impl Side {
    /// The window (with `proc` as its procedure) and what is in it. `island` gets the messages of its threads.
    pub unsafe fn start(island: HWND, proc: WNDPROC, scale: f32, tx: Sender<MediaMsg>) -> Option<Side> {
        let fonts = Fonts::plain()?;
        let hinst = GetModuleHandleW(null());
        let class = w("DynamicIslandRsDrawer");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = proc;
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassExW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(ex, class.as_ptr(), w("Island Drawer").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), hinst, null());
        if hwnd.is_null() {
            log("drawer: no window");
            return None;
        }
        let (items, opts) = load();
        let d = Drawer::new(fonts, scale, work_area(), items, opts);
        let on = load_setting("drawer").map_or(true, |v| v.trim() != "0");
        let (tx_icon, rx_icon) = channel::<String>();
        let size = (28.0 * scale).round().max(48.0) as i32;
        let post = island as isize;
        let _ = std::thread::Builder::new().name("drawer icons".into()).spawn(move || {
            // the shell wants COM on the thread that asks it
            unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
            for path in rx_icon {
                let pic = unsafe { shelf::icon(&path, size) };
                if tx.send(MediaMsg::SideIcon(path, pic)).is_err() {
                    break;
                }
                unsafe { PostMessageW(post as HWND, WM_MEDIA, 0, 0) };
            }
        });
        log(&format!("drawer: {} shortcuts, {}", d.items().len(), if on { "shown" } else { "switched off" }));
        Some(Side { hwnd, d, on, hidden: false, tracking: false, cure: 0, still: false, idle: true, shown: false, frame_at: (0, 0, 0, 0), dib: Dib::new(), last: Instant::now(), tx_icon, scale })
    }

    pub fn visible(&self) -> bool {
        self.on && !self.hidden
    }

    /// How soon the next frame is wanted (ms).
    pub fn next_tick(&self) -> Option<u32> {
        if self.visible() {
            self.d.next_tick_ms()
        } else {
            None
        }
    }

    unsafe fn present(&mut self) {
        if !self.visible() {
            return;
        }
        let f = self.d.render();
        if show_frame(self.hwnd, &mut self.dib, &f) {
            self.frame_at = (f.x, f.y, f.w, f.h);
            if !self.shown {
                self.shown = true;
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    /// One step of the animations.
    pub unsafe fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32();
        self.last = now;
        if self.visible() && (self.d.tick(dt) || !self.shown) {
            self.present();
        }
        self.idle = self.next_tick().is_none();
    }

    /// What the drawer asks for after something happened; true = it wants the file dialog.
    pub unsafe fn after(&mut self, live: Option<&Grabber>, island: HWND, tx: &Sender<MediaMsg>) -> bool {
        if self.idle && self.next_tick().is_some() {
            self.idle = false;
            self.last = Instant::now();
        }
        for p in self.d.take_icon_requests() {
            let _ = self.tx_icon.send(p);
        }
        if let Some((i, path)) = self.d.take_launch() {
            launch(i, path, island as isize, tx.clone());
        }
        if let Some(text) = self.d.take_changed() {
            save_file(LIST, &text);
        }
        if let Some(area) = self.d.take_glass_request() {
            self.first_picture(live, area);
        }
        if let Some(g) = live {
            let area = if self.visible() && !self.still { self.d.live_area() } else { None };
            g.watch(magnifier::SIDE, area, PACE);
        }
        if !self.shown {
            self.present();
        }
        self.d.take_dialog()
    }

    /// The picture the drawer opens over: a live one, else one still picture.
    unsafe fn first_picture(&mut self, live: Option<&Grabber>, area: (i32, i32, i32, i32)) {
        SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let grabbed = live.filter(|_| !self.still).and_then(|g| g.grab_now(magnifier::SIDE, area, PACE, Duration::from_millis(120)));
        if let Some(pic) = grabbed.filter(|p| !p.blank()) {
            if self.picture(live, pic) {
                return;
            }
        }
        let (x, y, wd, ht) = area;
        match capture(self.hwnd, x, y, wd, ht, self.cure >= 2) {
            Some(mut bgra) => {
                for p in bgra.chunks_exact_mut(4) {
                    p[3] = 255;
                }
                self.d.provide_live(LivePic { x, y, w: wd as usize, h: ht as usize, bgra });
            }
            None => {
                log("drawer: the screen grab failed, it opens without glass");
                self.d.glass_failed();
            }
        }
        self.last = Instant::now();
    }

    /// A new picture of the screen under the drawer. False = the drawer itself was in it (see `clean` in win.rs).
    pub unsafe fn picture(&mut self, live: Option<&Grabber>, pic: LivePic) -> bool {
        if !self.dib.shows_in(self.frame_at, &pic) {
            self.d.provide_live(pic);
            return true;
        }
        self.cure = self.cure.saturating_add(1);
        match self.cure {
            1 => log("magnifier: the drawer is in its own picture, a new magnifier"),
            2 => {
                log("magnifier: still there, the drawer is kept out of screen captures");
                SetWindowDisplayAffinity(self.hwnd, HIDDEN_FROM_CAPTURE);
                DwmFlush();
            }
            3 | 4 => {}
            _ => {
                log("magnifier: the drawer stays in the picture, its glass keeps a still one");
                self.still = true;
                if let Some(g) = live {
                    g.watch(magnifier::SIDE, None, PACE);
                }
                return false;
            }
        }
        if let Some(g) = live {
            g.renew(magnifier::SIDE);
        }
        false
    }

    /// Out of the way while the screen is photographed, and back.
    pub unsafe fn keep_out_of_capture(&self, on: bool) {
        // (one that is kept out for good already stays so)
        if self.visible() && self.cure < 2 {
            SetWindowDisplayAffinity(self.hwnd, if on { HIDDEN_FROM_CAPTURE } else { 0 });
        }
    }

    /// A mouse message of its window; false = not one that it uses.
    pub unsafe fn mouse(&mut self, msg: u32) -> bool {
        match msg {
            WM_MOUSEMOVE => {
                if !self.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    TrackMouseEvent(&mut t);
                    self.tracking = true;
                }
                let (x, y) = message_pos();
                self.d.pointer_move(x, y);
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.d.pointer_leave();
            }
            WM_LBUTTONDOWN => {
                SetCapture(self.hwnd);
                let (x, y) = message_pos();
                self.d.pointer_down(x, y);
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
                let (x, y) = message_pos();
                self.d.pointer_up(x, y);
            }
            WM_RBUTTONUP => {
                let (x, y) = message_pos();
                self.d.pointer_menu(x, y);
            }
            _ => return false,
        }
        true
    }

    /// The hand over what can be clicked.
    pub unsafe fn set_cursor(&self) {
        let (x, y) = cursor();
        SetCursor(LoadCursorW(null_mut(), if self.d.pointing(x, y) { IDC_HAND } else { IDC_ARROW }));
    }

    /// Once a second: full screen programs, the work area, the switches of Windows, the old drawer.
    pub unsafe fn poll(&mut self) {
        if !self.on {
            return;
        }
        close_old();
        self.d.set_screen(self.scale, work_area());
        self.d.set_system(transparency(), animations());
        let full = self.d.hide_full() && full_screen();
        if full != self.hidden {
            self.hidden = full;
            if full {
                self.d.collapse();
                ShowWindow(self.hwnd, SW_HIDE);
                self.shown = false;
            }
        } else if self.shown && !self.hidden {
            stay_on_top(self.hwnd, self.d.top_point());
        }
    }

    /// Its part of the menu of the tray icon.
    pub unsafe fn menu(&self) -> HMENU {
        let sub = CreatePopupMenu();
        if sub.is_null() {
            return sub;
        }
        let check = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        // (what needs a drawer on the screen is grey without one)
        let live = if self.on { MF_STRING } else { MF_STRING | MF_GRAYED };
        AppendMenuW(sub, live, CMD_TOGGLE, w("Открыть / закрыть").as_ptr());
        AppendMenuW(sub, check(self.on), CMD_SHOW, w("Показывать шторку").as_ptr());
        AppendMenuW(sub, MF_SEPARATOR, 0, null());
        AppendMenuW(sub, live, CMD_UP, w("Поднять выше").as_ptr());
        AppendMenuW(sub, live, CMD_DOWN, w("Опустить ниже").as_ptr());
        AppendMenuW(sub, check(self.d.opts().auto_close), CMD_AUTOCLOSE, w("Закрывать после запуска").as_ptr());
        AppendMenuW(sub, check(self.d.opts().sync), CMD_SYNC, w("Цвет и стекло как у островка").as_ptr());
        sub
    }

    /// A command of the menu; `was_open` = the drawer was open when the menu came up (the click on the menu is outside
    /// the drawer and has closed it meanwhile).
    pub unsafe fn command(&mut self, cmd: usize, was_open: bool) {
        match cmd {
            CMD_TOGGLE => {
                if self.visible() {
                    if was_open {
                        self.d.collapse();
                    } else {
                        self.d.expand();
                    }
                }
                return;
            }
            CMD_SHOW => {
                self.on = !self.on;
                save_setting("drawer", if self.on { "1" } else { "0" });
                (self.hidden, self.idle) = (false, true);
                if !self.on {
                    self.d.collapse();
                    ShowWindow(self.hwnd, SW_HIDE);
                    self.shown = false;
                }
                return;
            }
            CMD_UP => self.d.move_by(-0.08),
            CMD_DOWN => self.d.move_by(0.08),
            CMD_AUTOCLOSE => self.d.toggle_auto_close(),
            CMD_SYNC => self.d.toggle_sync(),
            _ => return,
        }
        save_opts(self.d.opts());
    }
}

/// The shortcuts and the settings: ours, else those of the PowerShell drawer, else three to start with.
fn load() -> (Vec<Item>, Opts) {
    let mut opts = Opts::load(load_setting);
    if let Some(text) = load_file_opt(LIST) {
        return (model::parse_items(&text), opts);
    }
    let old = std::env::var("LOCALAPPDATA").ok().and_then(|d| std::fs::read_to_string(Path::new(&d).join("IslandDrawer").join("settings.json")).ok());
    let items = match old.and_then(|j| model::import_old(&j)) {
        Some((items, theirs)) => {
            log("drawer: the shortcuts and settings of the PowerShell drawer are taken over");
            opts = theirs;
            save_opts(&opts);
            items
        }
        None => model::first_items(&std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()), |p| Path::new(p).exists()),
    };
    save_file(LIST, &model::items_text(&items));
    (items, opts)
}

fn save_opts(o: &Opts) {
    for (name, value) in o.pairs() {
        save_setting(name, &value);
    }
}

/// Starts a shortcut on a thread of its own (a slow disk must not stop the drawer) and reports how it went.
fn launch(i: usize, path: String, island: isize, tx: Sender<MediaMsg>) {
    let _ = std::thread::Builder::new().name("launch".into()).spawn(move || unsafe {
        CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        // this process has just had the click: what it starts may come to the front
        AllowSetForegroundWindow(ASFW_ANY);
        let file = w(&path);
        let dir = Some(Path::new(&path)).filter(|p| p.is_file()).and_then(|p| p.parent()).map(|d| w(&d.to_string_lossy()));
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpFile = file.as_ptr();
        info.lpDirectory = dir.as_ref().map_or(null(), |d| d.as_ptr());
        info.nShow = SW_SHOWNORMAL;
        let ok = ShellExecuteExW(&mut info) != 0;
        if !ok {
            log(&format!("drawer: cannot open {path} (error {})", GetLastError()));
        }
        if tx.send(MediaMsg::SideLaunched(i, ok)).is_ok() {
            PostMessageW(island as HWND, WM_MEDIA, 0, 0);
        }
        CoUninitialize();
    });
}

/// "+": programs, shortcuts, files; several at once. (A message loop runs inside.)
pub unsafe fn pick_files(owner: HWND) -> Vec<String> {
    let title = w("Что добавить в шторку? Программы, ярлыки, файлы");
    let filter: Vec<u16> = "Программы и ярлыки\0*.exe;*.lnk;*.url;*.bat;*.cmd\0Все файлы\0*.*\0\0".encode_utf16().collect();
    let mut buf = vec![0u16; 32_768];
    let mut o: OPENFILENAMEW = std::mem::zeroed();
    o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    o.hwndOwner = owner;
    o.lpstrFilter = filter.as_ptr();
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.lpstrTitle = title.as_ptr();
    o.Flags = OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_NODEREFERENCELINKS | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut o) == 0 {
        return Vec::new();
    }
    model::parse_multi_select(&buf)
}

/// The screen without the taskbar (of the main monitor).
unsafe fn work_area() -> (i32, i32, i32, i32) {
    let mut r: RECT = std::mem::zeroed();
    if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut core::ffi::c_void, 0) != 0 && r.right > r.left && r.bottom > r.top {
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    } else {
        (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    }
}

/// "Transparency effects" of Windows (on when the value is not there).
unsafe fn transparency() -> bool {
    let key = w("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let (mut value, mut size) = (1u32, 4u32);
    let res = RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), w("EnableTransparency").as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut value as *mut u32 as *mut core::ffi::c_void, &mut size);
    res != ERROR_SUCCESS || value != 0
}

/// "Animation effects" of Windows.
unsafe fn animations() -> bool {
    let mut on: BOOL = 1;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut BOOL as *mut core::ffi::c_void, 0);
    on != 0
}

/// The PowerShell drawer closes when this event of it is set: two drawers would sit on top of each other.
unsafe fn close_old() {
    let event = OpenEventW(EVENT_MODIFY_STATE, 0, w("Global\\IslandDrawerQuit").as_ptr());
    if !event.is_null() {
        SetEvent(event);
        CloseHandle(event);
        // this program starts with Windows and holds the drawer: the old one is not to be started next to it
        if autostart_enabled() {
            forget_old_autostart();
        }
    }
}

unsafe fn forget_old_autostart() {
    let mut key: HKEY = null_mut();
    if RegOpenKeyExW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
        return;
    }
    if RegDeleteValueW(key, w("IslandDrawer").as_ptr()) == 0 {
        log("drawer: the autostart of the PowerShell drawer is removed");
    }
    RegCloseKey(key);
}
