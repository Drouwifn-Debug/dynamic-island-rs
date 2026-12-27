//! Clicks through the tabs of a built program like a hurried person, with real mouse input (SendInput): slowly over a still
//! background, in quick succession over a moving one, and while the panel is still opening. The program is instrumented
//! (instrument.py) to log every press and release it handles: the number of the click (carried with the input), the tab
//! before and after, and how long the message had waited. The summary says which clicks did not switch the tab.
//!
//! probe <program.exe> <out dir> <label>
use std::collections::HashMap;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use dynamic_island::text::Fonts;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static OFFSET: AtomicI32 = AtomicI32::new(0);
static BG: AtomicIsize = AtomicIsize::new(0);

/// The height on the screen at which the names of the tabs are clicked.
const TAB_Y: i32 = 40;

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

/// Vivid stripes, a black band under the pill and a white "document": all of it slides with `off`.
unsafe fn draw(dc: HDC, width: i32, height: i32, off: i32) {
    // COLORREF is 0x00BBGGRR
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
        // a click that misses the island must not bring the background over it
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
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

unsafe fn messages() {
    let mut m: MSG = std::mem::zeroed();
    while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

unsafe fn pump(ms: u64) {
    let t = Instant::now();
    loop {
        messages();
        if t.elapsed() >= Duration::from_millis(ms) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The background slides, one step per frame of the screen.
unsafe fn slide(ms: u64) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        OFFSET.fetch_add(3, Ordering::Relaxed);
        repaint();
        messages();
        DwmFlush();
    }
}

unsafe fn wait(ms: u64, moving: bool) {
    if moving {
        slide(ms)
    } else {
        pump(ms)
    }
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
    let mut bits: *mut std::ffi::c_void = null_mut();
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

// ------------------------------------------------------------- the hand

/// A press or a release of the left button as the system reports a person's; `id` comes with the message.
unsafe fn button(flags: u32, id: usize) {
    let mut i: INPUT = std::mem::zeroed();
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: id };
    assert!(SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) == 1, "the input was refused");
}

/// The clicks made: number, part of the test, the tab aimed at.
#[derive(Default)]
struct Hand {
    clicks: Vec<(usize, &'static str, usize)>,
}

impl Hand {
    fn count(&mut self, part: &'static str, tab: usize) -> usize {
        let id = self.clicks.len() + 1;
        self.clicks.push((id, part, tab));
        id
    }

    /// Goes to the tab, presses, lets go 40 ms later; `rest` ms pass before whatever comes next.
    unsafe fn click(&mut self, part: &'static str, tab: usize, x: i32, moving: bool, rest: u64) {
        let id = self.count(part, tab);
        SetCursorPos(x, TAB_Y);
        wait(15, moving);
        button(MOUSEEVENTF_LEFTDOWN, id);
        wait(40, moving);
        button(MOUSEEVENTF_LEFTUP, id);
        wait(rest, moving);
    }
}

// ------------------------------------------------------------- what the program made of it

#[derive(Default, Clone, Copy)]
struct Seen {
    after_press: Option<usize>,
    after_release: Option<usize>,
    waited: u32,
}

/// Reads the lines "probe down #7: tab 3 -> 8, waited 4 ms" of the program's log.
fn seen(log: &str) -> HashMap<usize, Seen> {
    let mut out: HashMap<usize, Seen> = HashMap::new();
    for line in log.lines() {
        let Some(at) = line.find("probe ") else { continue };
        let rest = &line[at + 6..];
        let number = |from: &str, end: char| -> Option<usize> { rest.split_once(from)?.1.split(end).next()?.trim().parse().ok() };
        let (Some(id), Some(after), Some(waited)) = (number("#", ':'), number("-> ", ','), number("waited ", ' ')) else { continue };
        let s = out.entry(id).or_default();
        if rest.starts_with("down") {
            s.after_press = Some(after);
        } else {
            s.after_release = Some(after);
        }
        s.waited = s.waited.max(waited as u32);
    }
    out
}

fn summary(report: &mut String, hand: &Hand, log: &str) {
    let seen = seen(log);
    for part in ["calm", "quick", "opening", "film"] {
        let clicks: Vec<_> = hand.clicks.iter().filter(|c| c.1 == part).collect();
        let (mut at_press, mut by_release, mut waits, mut missed) = (0, 0, Vec::new(), Vec::new());
        for &&(id, _, tab) in &clicks {
            let s = seen.get(&id).copied().unwrap_or_default();
            waits.push(s.waited);
            if s.after_press == Some(tab) {
                at_press += 1;
            }
            if s.after_release == Some(tab) || (s.after_release.is_none() && s.after_press == Some(tab)) {
                by_release += 1;
            } else {
                let why = match (s.after_press, s.after_release) {
                    (None, None) => "never reached the program".to_string(),
                    (p, r) => format!("after press {p:?}, after release {r:?}"),
                };
                missed.push(format!("#{id} to tab {tab}: {why}"));
            }
        }
        waits.sort_unstable();
        say!(
            report,
            "{part}: {} clicks, switched {by_release} (at the press {at_press}), waited median {} ms, worst {} ms",
            clicks.len(),
            waits.get(waits.len() / 2).copied().unwrap_or(0),
            waits.last().copied().unwrap_or(0)
        );
        for m in missed {
            say!(report, "  missed {m}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (exe, dir, label) = (args[1].clone(), args[2].clone(), args[3].clone());
    let out = format!("{dir}/{label}");
    std::fs::create_dir_all(&out).unwrap();
    // settings and a log of its own for each build
    let home = std::env::temp_dir().join(format!("probe-{label}"));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("DynamicIslandRs")).unwrap();
    let mut report = String::new();
    let mut hand = Hand::default();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        say!(report, "{label}: screen {sw}x{sh}, dpi {}", GetDpiForSystem());

        let cls = w("probeBg");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(bg_proc);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = cls.as_ptr();
        RegisterClassExW(&wc);
        // not the whole screen: that would look like a full screen game, and the island would hide
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let bg = CreateWindowExW(style, cls.as_ptr(), w("probe").as_ptr(), WS_POPUP, 0, 0, sw, sh - 60, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        BG.store(bg as isize, Ordering::Relaxed);
        ShowWindow(bg, SW_SHOWNOACTIVATE);
        repaint();
        SetCursorPos(40, sh - 100);
        pump(800);

        let mut program = Command::new(&exe);
        program.env("LOCALAPPDATA", &home);
        if label.ends_with("-slow") {
            program.env("PROBE_SLOW", "1");
        }
        let mut child = program.spawn().expect("start the program");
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

        // the tab places are computed the way the program computes them
        let mut fonts = Fonts::system().expect("fonts");
        let names = ["Музыка", "Дела", "Погода", "Система", "Звук", "Буфер", "Сайты", "Полка", "Вид", "Ещё"];
        let widths: Vec<f32> = names.iter().map(|t| fonts.measure(t, 11.5, true)).collect();
        let total: f32 = widths.iter().map(|v| v + 20.0).sum();
        let mut x = (660.0 - total) / 2.0;
        let left = sw as f32 / 2.0 - 330.0;
        let tabs: Vec<i32> = widths
            .iter()
            .map(|v| {
                let c = x + (v + 18.0) / 2.0;
                x += v + 20.0;
                (left + c) as i32
            })
            .collect();
        let view = Area { x: (sw / 2 - 340).max(0), y: 0, w: 680.min(sw), h: 480.min(sh) };
        let hotkey = || {
            PostMessageW(island, WM_HOTKEY, 1, 0);
        };

        hotkey();
        pump(1500);
        shot(&out, "0-open", view);

        // 1. one click at a time, nothing moving behind
        for t in [7, 3, 8, 0, 4, 1, 6, 2, 9, 5] {
            hand.click("calm", t, tabs[t], false, 450);
        }
        pump(600);
        shot(&out, "1-calm-end", view);

        // 2. one after another, about eight a second, the background moving: the program draws all the time
        slide(500);
        for t in [3, 0, 8, 1, 9, 2, 7, 4, 6, 5, 0, 9, 1, 8, 2, 7, 3, 6, 4, 5, 8, 3, 9, 0, 7, 1, 6, 2, 5, 4] {
            hand.click("quick", t, tabs[t], true, 70);
        }
        slide(1500);
        shot(&out, "2-quick-end", view);

        // 3. a click while the panel is still opening
        for (t, after) in [(3, 150), (5, 150), (2, 250), (6, 250), (1, 350), (7, 350)] {
            // closed with the pointer on it (away from it, it would close by itself), then left and opened again
            hotkey();
            SetCursorPos(40, sh - 100);
            slide(900);
            hotkey();
            slide(after);
            hand.click("opening", t, tabs[t], true, 600);
        }
        shot(&out, "3-opening-end", view);

        // 4. what a change of tabs looks like: photographs from the press on
        hand.click("film", 0, tabs[0], true, 900);
        SetCursorPos(tabs[7], TAB_Y);
        slide(100);
        let id = hand.count("film", 7);
        let mut frames = Vec::new();
        let t = Instant::now();
        button(MOUSEEVENTF_LEFTDOWN, id);
        for k in 0..12 {
            frames.push((t.elapsed().as_millis(), grab(view)));
            slide(16);
            if k == 1 {
                button(MOUSEEVENTF_LEFTUP, id);
            }
        }
        for (k, (ms, v)) in frames.iter().enumerate() {
            save(&out, &format!("4-film-{k:02}-{ms}ms"), view, v);
        }
        pump(1000);

        let gone = child.try_wait().expect("wait");
        say!(report, "the program {}", match gone { Some(s) => format!("ended by itself: {s}"), None => "was still running at the end".into() });
        let _ = child.kill();
        let _ = child.wait();
    }
    let own = home.join("DynamicIslandRs").join("log.txt");
    let own = std::fs::read_to_string(own).unwrap_or_else(|e| format!("no log: {e}"));
    summary(&mut report, &hand, &own);
    say!(report, "---- log.txt of the program ----\n{own}");
    std::fs::write(format!("{out}/report.txt"), report).unwrap();
}
