//! Runs the built program over a busy background and uses the tab "Полка" like a person does: drags files onto the island
//! and away from it with real OLE drag and drop, clicks a tile, takes a screenshot, and opens the panel many times while
//! looking for a black background.
use std::ffi::c_void;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dynamic_island::shelfview::{ScreenAct, ShelfView};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Ole::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static BG: AtomicIsize = AtomicIsize::new(0);
static OFFSET: AtomicI32 = AtomicI32::new(0);
/// what was dropped on the background of the probe (files dragged away from the island)
static GOT: Mutex<Vec<String>> = Mutex::new(Vec::new());

const IID_DATA_OBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

macro_rules! say {
    ($log:expr, $($t:tt)*) => {{
        let line = format!($($t)*);
        println!("{}", line);
        $log.push_str(&line);
        $log.push('\n');
    }};
}

// ------------------------------------------------------------- the background

unsafe fn fill(dc: HDC, x: i32, y: i32, wd: i32, ht: i32, color: u32) {
    let brush = CreateSolidBrush(color);
    let r = RECT { left: x, top: y, right: x + wd, bottom: y + ht };
    FillRect(dc, &r, brush);
    DeleteObject(brush as _);
}

/// Vivid stripes, a black band under the pill and a white "document".
unsafe fn draw(dc: HDC, width: i32, height: i32, off: i32) {
    const C: [u32; 6] = [0x001E1EE6, 0x00009BFF, 0x0000DCF0, 0x0032B43C, 0x00E67828, 0x00B43CAA];
    let wd = 70;
    let mut x = -(off.rem_euclid(wd * 6));
    let mut i = 0;
    while x < width {
        fill(dc, x, 0, wd, height, C[i % 6]);
        x += wd;
        i += 1;
    }
    fill(dc, 0, 24, width, 7, 0x00101010);
    let doc_x = width / 2 - 260 + off.rem_euclid(240);
    fill(dc, doc_x, 190, 330, 250, 0x00FAFAFA);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0x00141414);
    for n in 0..11 {
        let line = w("Живой фон под островком: 1234567890 abcdefg");
        TextOutW(dc, doc_x + 14, 200 + n * 21, line.as_ptr(), line.len() as i32 - 1);
    }
}

unsafe extern "system" fn bg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // a click beside the island must not bring the background over it
        WM_MOUSEACTIVATE if hwnd as isize == BG.load(Ordering::Relaxed) => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut r);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, r.right, r.bottom);
            let old = SelectObject(mem, bmp as _);
            draw(mem, r.right, r.bottom, OFFSET.load(Ordering::Relaxed));
            BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn repaint() {
    let h = BG.load(Ordering::Relaxed) as HWND;
    InvalidateRect(h, null(), 0);
    UpdateWindow(h);
}

unsafe fn pump(ms: u64) {
    let t = Instant::now();
    loop {
        let mut m: MSG = std::mem::zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if t.elapsed() >= Duration::from_millis(ms) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

unsafe fn window(class: &str, ex: u32, r: (i32, i32, i32, i32)) -> HWND {
    let cls = w(class);
    let mut wc: WNDCLASSEXW = std::mem::zeroed();
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(bg_proc);
    wc.hInstance = GetModuleHandleW(null());
    wc.lpszClassName = cls.as_ptr();
    RegisterClassExW(&wc);
    let h = CreateWindowExW(ex, cls.as_ptr(), w(class).as_ptr(), WS_POPUP, r.0, r.1, r.2, r.3, null_mut(), null_mut(), GetModuleHandleW(null()), null());
    ShowWindow(h, SW_SHOWNOACTIVATE);
    h
}

// ------------------------------------------------------------- pictures of the screen

#[derive(Clone, Copy)]
struct Area {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

unsafe fn grab(r: Area) -> Vec<u8> {
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = r.w;
    bi.bmiHeader.biHeight = -r.h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = null_mut();
    let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let old = SelectObject(mem, bmp as _);
    BitBlt(mem, 0, 0, r.w, r.h, screen, r.x, r.y, SRCCOPY | CAPTUREBLT);
    let v = std::slice::from_raw_parts(bits as *const u8, (r.w * r.h * 4) as usize).to_vec();
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
    v
}

fn save(dir: &str, name: &str, r: Area, bgra: &[u8]) {
    let mut p = tiny_skia::Pixmap::new(r.w as u32, r.h as u32).unwrap();
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], 255]);
    }
    p.save_png(format!("{dir}/{name}.png")).unwrap();
}

unsafe fn shot(dir: &str, name: &str, r: Area) {
    let v = grab(r);
    save(dir, name, r, &v);
}

/// (mean brightness, share of nearly black pixels in percent)
fn darkness(v: &[u8]) -> (f32, f32) {
    let mut sum = 0u64;
    let mut dark = 0u64;
    for p in v.chunks_exact(4) {
        sum += p[0] as u64 + p[1] as u64 + p[2] as u64;
        dark += (p[0] < 30 && p[1] < 30 && p[2] < 30) as u64;
    }
    let n = (v.len() / 4).max(1) as f32;
    (sum as f32 / (n * 3.0), dark as f32 / n * 100.0)
}

unsafe fn cpu_ms(process: HANDLE) -> f64 {
    let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
    GetProcessTimes(process, &mut c, &mut e, &mut k, &mut u);
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
    t(k) + t(u)
}

// ------------------------------------------------------------- the hand (real input)

unsafe fn input(flags: u32, x: i32, y: i32) {
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x * 65535 / (sw - 1), dy: y * 65535 / (sh - 1), mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
}

unsafe fn mouse_to(x: i32, y: i32) {
    input(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, x, y);
}

unsafe fn button(down: bool) {
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: if down { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP }, time: 0, dwExtraInfo: 0 } } };
    SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
}

/// A click the way a person makes it.
unsafe fn click(x: i32, y: i32) {
    mouse_to(x, y);
    pump(120);
    button(true);
    pump(80);
    button(false);
    pump(200);
}

unsafe fn hotkey(island: HWND) {
    PostMessageW(island, WM_HOTKEY, 1, 0);
}

unsafe fn key(vk: u16, down: bool) {
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if down { 0 } else { KEYEVENTF_KEYUP }, time: 0, dwExtraInfo: 0 } } };
    SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
}

unsafe fn right_click(x: i32, y: i32) {
    mouse_to(x, y);
    pump(150);
    for flags in [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP] {
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        SendInput(1, &i, std::mem::size_of::<INPUT>() as i32);
        pump(80);
    }
    pump(200);
}

unsafe fn rect(h: HWND) -> RECT {
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut r);
    r
}

/// A value of the list of programs that start with Windows: set (`Some`) or looked for.
unsafe fn autostart(name: &str, set: Option<&str>) -> bool {
    let mut key: HKEY = null_mut();
    if RegOpenKeyExW(HKEY_CURRENT_USER, w("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(), 0, KEY_READ | KEY_SET_VALUE, &mut key) != 0 {
        return false;
    }
    let r = match set {
        Some(value) => {
            let v = w(value);
            RegSetValueExW(key, w(name).as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32)
        }
        None => RegQueryValueExW(key, w(name).as_ptr(), null(), null_mut(), null_mut(), null_mut()),
    };
    RegCloseKey(key);
    r == 0
}

/// Only how smooth the panel opens and closes, for comparing two builds on one machine.
fn smoothness(exe: &str, dir: &str) {
    let home = std::env::temp_dir().join("probe-fps");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("DynamicIslandRs")).unwrap();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let bg = window("probeBg", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, (0, 0, sw, sh - 60));
        BG.store(bg as isize, Ordering::Relaxed);
        repaint();
        pump(500);
        let mut child = Command::new(exe).env("LOCALAPPDATA", &home).spawn().expect("start the program");
        let class = w("DynamicIslandRs");
        let mut island: HWND = null_mut();
        for _ in 0..100 {
            pump(100);
            island = FindWindowW(class.as_ptr(), null());
            if !island.is_null() && IsWindowVisible(island) != 0 {
                break;
            }
        }
        pump(5000);
        for _ in 0..20 {
            hotkey(island);
            pump(900);
            hotkey(island);
            pump(900);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    let log = std::fs::read_to_string(home.join("DynamicIslandRs").join("log.txt")).unwrap_or_default();
    // "animation: N frames in M ms = ... | draw D ms": the first two are the start of the program
    let (mut frames, mut ms, mut draw) = (0.0f64, 0.0f64, 0.0f64);
    for line in log.lines().filter_map(|l| l.split("animation: ").nth(1)).skip(2) {
        let v: Vec<&str> = line.split_whitespace().collect();
        let n: f64 = v[0].parse().unwrap_or(0.0);
        frames += n;
        ms += v[3].parse().unwrap_or(0.0);
        draw += n * line.split("draw ").nth(1).and_then(|d| d.split_whitespace().next()).and_then(|d| d.parse().ok()).unwrap_or(0.0);
    }
    let out = format!("{exe}: {:.1} fps ({frames} frames in {ms} ms), draw {:.2} ms a frame\n", frames * 1000.0 / ms.max(1.0), draw / frames.max(1.0));
    print!("{out}");
    let path = format!("{dir}/fps.txt");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(path, old + &out).unwrap();
}

/// The middle of an item of a popup menu of another program.
unsafe fn menu_item(menu: HWND, i: u32) -> Option<(i32, i32)> {
    // MN_GETHMENU
    let h = SendMessageW(menu, 0x01E1, 0, 0) as HMENU;
    let mut r: RECT = std::mem::zeroed();
    (!h.is_null() && GetMenuItemRect(null_mut(), h, i, &mut r) != 0 && r.right > r.left).then(|| ((r.left + r.right) / 2, (r.top + r.bottom) / 2))
}

/// The window of the side drawer is as big as what it shows.
unsafe fn drawer_open(d: HWND) -> bool {
    let r = rect(d);
    IsWindowVisible(d) != 0 && r.bottom - r.top > 200 && r.right - r.left > 70
}

/// The window of the island is as big as what it shows.
unsafe fn is_open(island: HWND) -> bool {
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(island, &mut r);
    IsWindowVisible(island) != 0 && r.bottom - r.top > 300
}

unsafe fn is_on_top(island: HWND, x: i32, y: i32) -> bool {
    GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == island
}

/// A click on the icon in the tray, as the Explorer passes it on.
unsafe fn tray_click(island: HWND) {
    PostMessageW(island, WM_APP + 2, 0, WM_LBUTTONDOWN as isize);
    pump(60);
    PostMessageW(island, WM_APP + 2, 0, WM_LBUTTONUP as isize);
}

/// The probe plays "music" the way a player does: a media session of Windows with a title and no cover.
#[cfg(not(windows))]
fn player(_hwnd: isize) -> Result<(), String> {
    Err("not Windows".into())
}

#[cfg(windows)]
fn player(hwnd: isize) -> windows::core::Result<windows::Media::SystemMediaTransportControls> {
    use windows::core::{factory, HSTRING};
    use windows::Media::{MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls};
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(windows::Win32::Foundation::HWND(hwnd as *mut c_void))? };
    controls.SetIsEnabled(true)?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    let shown = controls.DisplayUpdater()?;
    shown.SetType(MediaPlaybackType::Music)?;
    let music = shown.MusicProperties()?;
    music.SetTitle(&HSTRING::from("Get Lucky"))?;
    music.SetArtist(&HSTRING::from("Daft Punk"))?;
    shown.Update()?;
    controls.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
    Ok(controls)
}

// ------------------------------------------------------------- drag and drop

unsafe fn release(obj: *mut c_void) {
    let table = *(obj as *const *const [usize; 3]);
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute((*table)[2]);
    f(obj);
}

#[repr(C)]
struct ItemTable {
    unknown: [usize; 3],
    bind: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT,
}

/// The data object the Explorer would drag for this file.
unsafe fn data_of(path: &str) -> *mut c_void {
    let mut item: *mut c_void = null_mut();
    let hr = SHCreateItemFromParsingName(w(path).as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item);
    assert!(hr >= 0, "no shell item for {path}: {hr:#x}");
    let table = &**(item as *const *const ItemTable);
    let mut data: *mut c_void = null_mut();
    let hr = (table.bind)(item, null_mut(), &BHID_DataObject, &IID_DATA_OBJECT, &mut data);
    assert!(hr >= 0, "no data object: {hr:#x}");
    release(item);
    data
}

/// Drags the file from the source window to `to`; `mid` runs while the button is still down over the target.
unsafe fn drag_in(src: HWND, from: (i32, i32), to: (i32, i32), path: &str, mid: impl FnOnce() + Send + 'static) -> (HRESULT, u32) {
    let data = data_of(path);
    mouse_to(from.0, from.1);
    pump(150);
    button(true);
    pump(200);
    let hand = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        for i in 1..=20 {
            mouse_to(from.0 + (to.0 - from.0) * i / 20, from.1 + (to.1 - from.1) * i / 20);
            std::thread::sleep(Duration::from_millis(25));
        }
        std::thread::sleep(Duration::from_millis(500));
        mouse_to(to.0 + 1, to.1);
        std::thread::sleep(Duration::from_millis(200));
        mid();
        button(false);
    });
    let mut effect = 0u32;
    let hr = SHDoDragDrop(src, data, null_mut(), DROPEFFECT_COPY | DROPEFFECT_LINK | DROPEFFECT_MOVE, &mut effect);
    let _ = hand.join();
    release(data);
    pump(300);
    (hr, effect)
}

#[repr(C)]
struct TargetTable {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    drag_enter: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    drop: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

#[repr(C)]
struct DataTable {
    unknown: [usize; 3],
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
}

#[repr(C)]
struct Target {
    table: *const TargetTable,
}

unsafe extern "system" fn qi(this: *mut c_void, _iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    *out = this;
    0
}
unsafe extern "system" fn add_ref(_this: *mut c_void) -> u32 {
    2
}
unsafe extern "system" fn rel(_this: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn enter(_t: *mut c_void, _d: *mut c_void, _k: u32, _p: POINTL, e: *mut u32) -> HRESULT {
    *e &= DROPEFFECT_COPY;
    0
}
unsafe extern "system" fn over(_t: *mut c_void, _k: u32, _p: POINTL, e: *mut u32) -> HRESULT {
    *e &= DROPEFFECT_COPY;
    0
}
unsafe extern "system" fn leave(_t: *mut c_void) -> HRESULT {
    0
}
unsafe extern "system" fn dropped(_t: *mut c_void, data: *mut c_void, _k: u32, _p: POINTL, e: *mut u32) -> HRESULT {
    let f = FORMATETC { cfFormat: CF_HDROP, ptd: null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 };
    let mut m: STGMEDIUM = std::mem::zeroed();
    let table = &**(data as *const *const DataTable);
    if (table.get_data)(data, &f, &mut m) >= 0 {
        let list = m.u.hGlobal as HDROP;
        for i in 0..DragQueryFileW(list, u32::MAX, null_mut(), 0) {
            let mut buf = vec![0u16; 1024];
            let n = DragQueryFileW(list, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
            GOT.lock().unwrap().push(String::from_utf16_lossy(&buf[..n]));
        }
        ReleaseStgMedium(&mut m);
    }
    *e &= DROPEFFECT_COPY;
    0
}
static TARGET: TargetTable = TargetTable { query_interface: qi, add_ref, release: rel, drag_enter: enter, drag_over: over, drag_leave: leave, drop: dropped };

// ------------------------------------------------------------- the run

fn files() -> (String, String, String, std::path::PathBuf) {
    let dir = std::env::temp_dir().join("probe-files");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = tiny_skia::Pixmap::new(320, 200).unwrap();
    for (i, d) in p.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % 320, i / 320);
        let sun = (x as i32 - 230).pow(2) + (y as i32 - 70).pow(2) < 40 * 40;
        let c = if sun { [255, 214, 80] } else if y > 140 { [30, 80, 70] } else { [(70 + y) as u8, 110, (230 - y) as u8] };
        d.copy_from_slice(&[c[0], c[1], c[2], 255]);
    }
    let png = dir.join("закат над морем.png");
    p.save_png(&png).unwrap();
    let bat = dir.join("open-me.bat");
    std::fs::write(&bat, "@echo off\r\necho ok> \"%~dp0opened.txt\"\r\n").unwrap();
    let folder = dir.join("Проект «островок»");
    std::fs::create_dir_all(&folder).unwrap();
    let s = |p: &std::path::Path| p.to_str().unwrap().to_string();
    (s(&png), s(&bat), s(&folder), dir)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (exe, dir) = (args[1].clone(), args[2].clone());
    std::fs::create_dir_all(&dir).unwrap();
    if args.get(3).is_some_and(|a| a == "fps") {
        return smoothness(&exe, &dir);
    }
    // settings, a log and screenshots of its own
    let home = std::env::temp_dir().join("probe-home");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("DynamicIslandRs")).unwrap();
    let data = home.join("DynamicIslandRs").to_str().unwrap().to_string();
    let mut log = String::new();
    let (png, bat, folder, files_dir) = files();
    // the settings of the PowerShell drawer: its shortcuts are taken over
    let old_dir = home.join("IslandDrawer");
    std::fs::create_dir_all(&old_dir).unwrap();
    let esc = |s: &str| s.replace('\\', "\\\\");
    let json = format!("\u{feff}{{\"items\":[{{\"n\":\"open-me\",\"p\":\"{}\"}},{{\"n\":\"Блокнот\",\"p\":\"{}\"}},{{\"n\":\"\",\"p\":\"https://example.com\"}}],\"posY\":0.5,\"autoClose\":true}}", esc(&bat), esc("C:\\Windows\\System32\\notepad.exe"));
    std::fs::write(old_dir.join("settings.json"), json).unwrap();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(null());
        // as if the PowerShell drawer were running, and both it and this program started with Windows
        let old_quit = CreateEventW(null(), 0, 0, w("Global\\IslandDrawerQuit").as_ptr());
        autostart("DynamicIslandRs", Some("x"));
        autostart("IslandDrawer", Some("wscript.exe x"));
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        say!(log, "screen {sw}x{sh}, dpi {}", GetDpiForSystem());

        // not the whole screen: that would look like a full screen game, and the island would hide
        let bg = window("probeBg", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, (0, 0, sw, sh - 60));
        BG.store(bg as isize, Ordering::Relaxed);
        repaint();
        let target = Box::leak(Box::new(Target { table: &TARGET }));
        let hr = RegisterDragDrop(bg, target as *mut Target as *mut c_void);
        say!(log, "probe drop target: {hr:#x}");
        // files are dragged from a little window in the corner
        let src = window("probeSrc", WS_EX_TOPMOST | WS_EX_TOOLWINDOW, (20, sh - 130, 90, 50));
        repaint();
        pump(800);

        let view = Area { x: (sw / 2 - 400).max(0), y: 0, w: 800.min(sw), h: 560.min(sh) };
        let from = (60, sh - 105);
        let away = (60, sh - 200);

        let mut child = Command::new(&exe).env("LOCALAPPDATA", &home).spawn().expect("start the program");
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, child.id());
        let class = w("DynamicIslandRs");
        let mut island: HWND = null_mut();
        for _ in 0..100 {
            pump(100);
            island = FindWindowW(class.as_ptr(), null());
            if !island.is_null() && IsWindowVisible(island) != 0 {
                break;
            }
        }
        assert!(!island.is_null(), "the island did not appear");
        pump(3000);
        shot(&dir, "01-pill", view);

        // the places on the shelf (the panel is 660 wide in the middle, the tab starts 26 from its left, 72 from the top)
        let origin = (sw / 2 - 330 + 26, 72);
        let at = |p: (f32, f32)| (origin.0 + p.0 as i32, origin.1 + p.1 as i32);
        let tile = |i: i32| at((64.0 + 112.0 * (i % 5) as f32, 204.0 + 104.0 * (i / 5) as f32));

        // 1. a picture onto the closed pill
        let (d, v) = (dir.clone(), view);
        let r = drag_in(src, from, (sw / 2, 28), &png, move || shot(&d, "02-drag-over-pill", v));
        say!(log, "drop on the pill: {:#x}, effect {}", r.0, r.1);
        mouse_to(away.0, away.1);
        pump(350);
        shot(&dir, "03-pill-says", view);
        pump(2500);

        // 2. a file onto the open panel (another tab): the shelf must show
        hotkey(island);
        pump(1300);
        let (d, v) = (dir.clone(), view);
        let r = drag_in(src, from, (sw / 2, 330), &bat, move || shot(&d, "04-drag-over-panel", v));
        say!(log, "drop on the panel: {:#x}, effect {}", r.0, r.1);
        pump(1500);
        shot(&dir, "05-shelf-after-drop", view);

        // 3. a folder onto the shelf: the zone lights up
        hotkey(island);
        pump(1100);
        hotkey(island);
        pump(1300);
        let (d, v) = (dir.clone(), view);
        let r = drag_in(src, from, at(ShelfView::zone_point()), &folder, move || shot(&d, "06-drag-over-zone", v));
        say!(log, "drop of a folder: {:#x}, effect {}", r.0, r.1);
        pump(1800);
        shot(&dir, "07-three-tiles", view);
        say!(log, "shelf.txt:\n{}", std::fs::read_to_string(format!("{data}\\shelf.txt")).unwrap_or_else(|e| format!("({e})")));

        // 4. a click opens the file (the order: folder, bat, picture)
        let p = tile(1);
        click(p.0, p.1);
        pump(2500);
        say!(log, "the clicked file was opened: {}", files_dir.join("opened.txt").exists());
        shot(&dir, "08-after-open", view);

        // 5. a tile is dragged away to another program
        mouse_to(away.0, away.1);
        pump(400);
        hotkey(island);
        pump(1500);
        let p = tile(2);
        mouse_to(p.0, p.1);
        pump(300);
        shot(&dir, "09-hover-tile", view);
        button(true);
        pump(200);
        for i in 1..=4 {
            mouse_to(p.0 + 8 * i, p.1);
            pump(60);
        }
        let goal = (sw - 90, sh - 150);
        for i in 1..=16 {
            mouse_to(p.0 + 32 + (goal.0 - p.0 - 32) * i / 16, p.1 + (goal.1 - p.1) * i / 16);
            pump(40);
            if i == 9 {
                shot(&dir, "10-drag-out", Area { x: 0, y: 0, w: sw, h: sh });
            }
        }
        pump(400);
        button(false);
        pump(1200);
        say!(log, "dragged out and received: {:?}", GOT.lock().unwrap());
        say!(log, "the picture is still where it was: {}", std::path::Path::new(&png).exists());
        shot(&dir, "11-after-drag-out", view);

        // 6. the screenshot button
        hotkey(island);
        pump(1500);
        let p = at(ShelfView::screen_point(ScreenAct::Shot));
        click(p.0, p.1);
        pump(250);
        mouse_to(away.0, away.1);
        pump(1500);
        shot(&dir, "12-after-screenshot", view);
        pump(1500);
        say!(log, "picture on the clipboard: {}", IsClipboardFormatAvailable(8) != 0);
        let shots: Vec<_> = std::fs::read_dir(format!("{data}\\Screenshots")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        say!(log, "screenshot files: {shots:?}");
        if let Some(f) = shots.first() {
            std::fs::copy(f, format!("{dir}/13-saved-screenshot.png")).unwrap();
        }
        hotkey(island);
        pump(1800);
        shot(&dir, "14-shelf-with-screenshot", view);
        say!(log, "cpu, shelf open and still: {:.0}% of one core", {
            let (c0, t0) = (cpu_ms(process), Instant::now());
            pump(3000);
            (cpu_ms(process) - c0) / (t0.elapsed().as_secs_f64() * 1000.0) * 100.0
        });

        // 7. a tile is removed, then everything
        let p = tile(1);
        mouse_to(p.0, p.1);
        pump(400);
        click(p.0 + 39, p.1 - 36);
        pump(700);
        shot(&dir, "15-one-removed", view);
        click(at((571.0, 125.0)).0, at((571.0, 125.0)).1);
        pump(900);
        shot(&dir, "16-cleared", view);
        say!(log, "shelf.txt after clearing: {:?}", std::fs::read_to_string(format!("{data}\\shelf.txt")));
        hotkey(island);
        pump(1200);

        // 8. opening and closing many times over a still screen (and sometimes a moved one): never a black background
        mouse_to(away.0, away.1);
        pump(1000);
        let panel = Area { x: sw / 2 - 300, y: 80, w: 600, h: 430 };
        let waits = [40u64, 90, 160, 320, 700];
        let mut worst = (255.0f32, 0.0f32);
        let mut frames = 0;
        for round in 0..30u64 {
            if round % 7 == 3 {
                OFFSET.fetch_add(37, Ordering::Relaxed);
                repaint();
                pump(300);
            }
            hotkey(island);
            let t = Instant::now();
            for (k, at) in waits.iter().enumerate() {
                pump(at.saturating_sub(t.elapsed().as_millis() as u64));
                let v = grab(panel);
                let (mean, dark) = darkness(&v);
                // the first grabs come while the panel is still growing: the background shows around it
                frames += 1;
                if mean < worst.0 {
                    worst.0 = mean;
                }
                if dark > worst.1 {
                    worst.1 = dark;
                }
                if dark > 40.0 {
                    say!(log, "round {round}, {} ms: mean {mean:.0}, {dark:.0}% black", waits[k]);
                    save(&dir, &format!("20-dark-{round}-{}", waits[k]), panel, &v);
                }
            }
            if round == 0 {
                shot(&dir, "17-open-again", view);
            }
            hotkey(island);
            pump(if round % 3 == 0 { 1600 } else { 500 });
        }
        say!(log, "{frames} pictures of the opening panel: darkest mean {:.0}, most black pixels {:.0}%", worst.0, worst.1);

        // 9. closing: the pointer going away does nothing; a click outside and Esc close, a drag outside does not
        mouse_to(away.0, away.1);
        pump(1000);
        click(sw / 2, 24);
        pump(1200);
        say!(log, "opened by a click on the pill: {}", is_open(island));
        mouse_to(away.0, away.1);
        pump(4000);
        say!(log, "4 s after the pointer went away it is still open: {}", is_open(island));
        mouse_to(60, sh - 300);
        button(true);
        pump(80);
        for i in 1..=8 {
            mouse_to(60 + 20 * i, sh - 300);
            pump(30);
        }
        button(false);
        pump(700);
        say!(log, "a drag outside left it open: {}", is_open(island));
        click(sw / 2 - 320, 400);
        pump(600);
        say!(log, "a click inside left it open: {}", is_open(island));
        shot(&dir, "30-still-open", view);
        click(away.0, away.1);
        pump(900);
        say!(log, "a click outside closed it: {}", !is_open(island));
        hotkey(island);
        pump(1200);
        mouse_to(away.0, away.1);
        pump(100);
        button(true);
        button(false);
        pump(900);
        say!(log, "a tap outside closed it: {}", !is_open(island));
        hotkey(island);
        pump(1200);
        say!(log, "open again for Esc: {}", is_open(island));
        key(VK_ESCAPE, true);
        pump(70);
        key(VK_ESCAPE, false);
        pump(900);
        say!(log, "Esc closed it: {}", !is_open(island));

        // 10. the icon in the tray
        tray_click(island);
        pump(1200);
        say!(log, "the tray icon opened it: {}", is_open(island));
        for round in 0..3 {
            tray_click(island);
            let t = Instant::now();
            while is_open(island) && t.elapsed() < Duration::from_millis(4000) {
                pump(50);
            }
            say!(log, "the tray icon closed it: {} after {} ms", !is_open(island), t.elapsed().as_millis());
            pump(500);
            tray_click(island);
            pump(1200);
            say!(log, "round {round}: and opened again: {}", is_open(island));
        }
        tray_click(island);
        pump(1500);
        say!(log, "closed for the next check: {}", !is_open(island));

        // 11. another "always on top" window over the pill: the island takes its place back
        let cover = window("probeCover", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, (sw / 2 - 90, 0, 180, 70));
        SetWindowPos(cover, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        pump(30);
        let under = !is_on_top(island, sw / 2, 22);
        pump(2300);
        say!(log, "a window was put over the pill: {under}; the island is on top again: {}", is_on_top(island, sw / 2, 22));
        DestroyWindow(cover);
        pump(500);
        let overlay = window("probeOverlay", WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, (0, 0, sw, sh));
        SetWindowPos(overlay, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        pump(2300);
        say!(log, "an overlay over the whole screen stays above: {}", !is_on_top(island, sw / 2, 22));
        DestroyWindow(overlay);
        pump(1500);

        // 12. another resolution: the island moves to the new middle
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        mode.dmPelsWidth = 800;
        mode.dmPelsHeight = 600;
        mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
        let changed = ChangeDisplaySettingsW(&mode, 0);
        pump(2500);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(island, &mut r);
        let nw = GetSystemMetrics(SM_CXSCREEN);
        say!(log, "resolution changed ({changed}) to {nw} wide: the middle of the island is at {}, of the screen at {}", (r.left + r.right) / 2, nw / 2);
        let drawer = FindWindowW(w("DynamicIslandRsDrawer").as_ptr(), null());
        say!(log, "the drawer's right edge at {} wide: {}", nw, rect(drawer).right);
        ChangeDisplaySettingsW(null(), 0);
        pump(2500);
        say!(log, "and back: the drawer's right edge {}", rect(drawer).right);
        GetWindowRect(island, &mut r);
        say!(log, "and back: the island at {}, the screen at {}", (r.left + r.right) / 2, GetSystemMetrics(SM_CXSCREEN) / 2);

        // 13. a track without a cover: it is found on the internet
        let music = player(src as isize);
        match &music {
            Ok(_) => say!(log, "the probe plays a track"),
            Err(e) => say!(log, "the probe could not start a media session: {e}"),
        }
        pump(8000);
        shot(&dir, "31-pill-music", view);
        hotkey(island);
        pump(1500);
        shot(&dir, "32-panel-music", view);

        // 14. the side drawer: taken over from the PowerShell one, opened, used, closed
        hotkey(island);
        pump(1500);
        say!(log, "drawer window shown: {}", !drawer.is_null() && IsWindowVisible(drawer) != 0);
        say!(log, "the old drawer was asked to close: {}", WaitForSingleObject(old_quit, 0) == 0);
        say!(log, "the old drawer's autostart was removed: {}; ours is there: {}", !autostart("IslandDrawer", None), autostart("DynamicIslandRs", None));
        say!(log, "drawer.txt:\n{}", std::fs::read_to_string(format!("{data}\\drawer.txt")).unwrap_or_else(|e| format!("({e})")));
        let mut wa: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
        let cy = (wa.top + wa.bottom) / 2;
        say!(log, "work area {}x{}", wa.right - wa.left, wa.bottom - wa.top);
        let side = Area { x: wa.right - 360, y: (cy - 250).max(0), w: 360, h: 500 };
        let handle = (wa.right - 9, cy);
        // four places in one column: three shortcuts and "+"
        let place = |i: i32| (wa.right - 35, cy - 75 + 50 * i);
        repaint();
        mouse_to(away.0, away.1);
        pump(1500);
        say!(log, "drawer handle: {:?}", { let r = rect(drawer); (r.right - r.left, r.bottom - r.top) });
        shot(&dir, "40-drawer-handle", side);
        mouse_to(handle.0, handle.1);
        pump(800);
        shot(&dir, "41-drawer-hover", side);
        click(handle.0, handle.1);
        pump(1500);
        say!(log, "a click on the handle opened it: {}", drawer_open(drawer));
        shot(&dir, "42-drawer-open", side);
        let p = place(1);
        mouse_to(p.0, p.1);
        pump(900);
        shot(&dir, "43-drawer-tooltip", side);
        OFFSET.fetch_add(35, Ordering::Relaxed);
        repaint();
        pump(900);
        shot(&dir, "44-drawer-live-glass", side);
        say!(log, "cpu, drawer open and still: {:.0}% of one core", {
            let (c0, t0) = (cpu_ms(process), Instant::now());
            pump(3000);
            (cpu_ms(process) - c0) / (t0.elapsed().as_secs_f64() * 1000.0) * 100.0
        });
        right_click(p.0, p.1);
        pump(600);
        shot(&dir, "45-drawer-edit", side);
        right_click(p.0, p.1);
        pump(400);
        let _ = std::fs::remove_file(files_dir.join("opened.txt"));
        let p = place(0);
        click(p.0, p.1);
        pump(2500);
        say!(log, "the shortcut was launched: {}; the drawer closed after it: {}", files_dir.join("opened.txt").exists(), !drawer_open(drawer));
        shot(&dir, "46-drawer-after-launch", side);
        click(handle.0, handle.1);
        pump(1200);
        let was = drawer_open(drawer);
        click(away.0, away.1);
        pump(900);
        say!(log, "open: {was}; a click outside closed it: {}", !drawer_open(drawer));
        click(handle.0, handle.1);
        pump(1200);
        let was = drawer_open(drawer);
        key(VK_ESCAPE, true);
        pump(70);
        key(VK_ESCAPE, false);
        pump(900);
        say!(log, "open: {was}; Esc closed it: {}", !drawer_open(drawer));
        // a file dragged onto the closed handle
        let (d, v) = (dir.clone(), side);
        let r = drag_in(src, from, handle, &png, move || shot(&d, "47-drawer-drag-over", v));
        pump(1800);
        say!(log, "drop on the drawer: {:#x}, effect {}; still open: {}", r.0, r.1, drawer_open(drawer));
        say!(log, "drawer.txt:\n{}", std::fs::read_to_string(format!("{data}\\drawer.txt")).unwrap_or_else(|e| format!("({e})")));
        shot(&dir, "48-drawer-after-drop", side);
        // "+": five places now, the last one
        click(wa.right - 35, cy + 100);
        pump(3000);
        let title = w("Что добавить в шторку? Программы, ярлыки, файлы");
        let dialog = FindWindowW(w("#32770").as_ptr(), title.as_ptr());
        say!(log, "the file dialog came up: {}; the drawer stayed open: {}", !dialog.is_null(), drawer_open(drawer));
        shot(&dir, "49-drawer-dialog", Area { x: 0, y: 0, w: sw, h: sh });
        if !dialog.is_null() {
            PostMessageW(dialog, WM_COMMAND, 2, 0);
            pump(1000);
        }
        click(away.0, away.1);
        pump(900);
        say!(log, "dialog gone: {}; a click outside closed the drawer: {}", FindWindowW(w("#32770").as_ptr(), title.as_ptr()).is_null(), !drawer_open(drawer));

        // 15. the menu of the tray: "Шторка" opens it
        mouse_to(sw / 2, sh - 100);
        pump(300);
        PostMessageW(island, WM_APP + 2, 0, WM_RBUTTONUP as isize);
        pump(1000);
        let menu = FindWindowW(w("#32768").as_ptr(), null());
        say!(log, "tray menu: {}", !menu.is_null());
        if !menu.is_null() {
            let m = rect(menu);
            // the second item is "Шторка"
            let item = menu_item(menu, 1);
            say!(log, "the item of the drawer in the menu: {item:?} (menu {},{} - {},{})", m.left, m.top, m.right, m.bottom);
            let p = item.unwrap_or(((m.left + m.right) / 2, m.top + (m.bottom - m.top) * 3 / 11));
            mouse_to(p.0, p.1);
            pump(1500);
            shot(&dir, "50-tray-menu", Area { x: 0, y: 0, w: sw, h: sh });
            let mut sub: HWND = null_mut();
            let mut h: HWND = null_mut();
            for _ in 0..8 {
                h = FindWindowExW(null_mut(), h, w("#32768").as_ptr(), null());
                if h.is_null() {
                    break;
                }
                if h != menu && IsWindowVisible(h) != 0 {
                    sub = h;
                }
            }
            say!(log, "submenu of the drawer: {}", !sub.is_null());
            if !sub.is_null() {
                let s = rect(sub);
                let p = menu_item(sub, 0).unwrap_or(((s.left + s.right) / 2, s.top + 13));
                click(p.0, p.1);
                pump(1500);
                say!(log, "the menu opened the drawer: {}", drawer_open(drawer));
                shot(&dir, "51-drawer-from-menu", side);
                click(away.0, away.1);
                pump(900);
            }
        }
        key(VK_ESCAPE, true);
        key(VK_ESCAPE, false);
        pump(1500);
        say!(log, "cpu, everything closed: {:.0}% of one core", {
            let (c0, t0) = (cpu_ms(process), Instant::now());
            pump(5000);
            (cpu_ms(process) - c0) / (t0.elapsed().as_secs_f64() * 1000.0) * 100.0
        });

        let gone = child.try_wait().expect("wait");
        say!(log, "the program {}", match gone { Some(s) => format!("ended by itself: {s}"), None => "was still running at the end".into() });
        let _ = child.kill();
        let _ = child.wait();
        CloseHandle(process);
    }
    let own = std::fs::read_to_string(format!("{data}\\log.txt")).unwrap_or_else(|e| format!("no log: {e}"));
    say!(log, "---- log.txt of the program ----\n{own}");
    std::fs::write(format!("{dir}/report.txt"), log).unwrap();
}
