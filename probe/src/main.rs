//! Runs the built program over a busy background, drives it like a user and photographs the screen:
//! what the glass looks like on a real Windows, whether it follows the screen, how smooth it is, what it costs.
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use dynamic_island::text::Fonts;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static OFFSET: AtomicI32 = AtomicI32::new(0);
static BG: AtomicIsize = AtomicIsize::new(0);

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
        std::thread::sleep(Duration::from_millis(5));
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

/// (mean difference of a channel, share of pixels that differ by more than 8 in any channel)
fn differ(a: &[u8], b: &[u8]) -> (f32, f32) {
    let mut sum = 0u64;
    let mut big = 0u64;
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let mut most = 0;
        for c in 0..3 {
            let d = p[c].abs_diff(q[c]);
            sum += d as u64;
            most = most.max(d);
        }
        big += (most > 8) as u64;
    }
    let n = (a.len() / 4).max(1) as f32;
    (sum as f32 / (n * 3.0), big as f32 / n * 100.0)
}

/// Photographs `r` over and over for `ms`: how often its picture changes and how even that is.
unsafe fn watch(log: &mut String, name: &str, r: Area, ms: u64, moving: bool) {
    let start = Instant::now();
    let mut last = grab(r);
    let mut changed = Instant::now();
    let mut gaps: Vec<f32> = Vec::new();
    let (mut shots, mut slid) = (0, Instant::now());
    while start.elapsed() < Duration::from_millis(ms) {
        if moving && slid.elapsed() >= Duration::from_millis(16) {
            slid = Instant::now();
            OFFSET.fetch_add(3, Ordering::Relaxed);
            repaint();
        }
        messages();
        let cur = grab(r);
        shots += 1;
        if cur != last {
            gaps.push(changed.elapsed().as_secs_f32() * 1000.0);
            changed = Instant::now();
            last = cur;
        }
    }
    let total = start.elapsed().as_secs_f32();
    let n = gaps.len();
    let mut s = gaps.clone();
    if !s.is_empty() {
        s.remove(0);
    }
    s.sort_by(|a, b| a.total_cmp(b));
    let pick = |q: f32| if s.is_empty() { 0.0 } else { s[((s.len() - 1) as f32 * q) as usize] };
    say!(log, "{name}: {n} changes in {total:.1} s ({:.0}/s), {shots} photographs; gap ms: median {:.1}, 90% {:.1}, 99% {:.1}, max {:.1}",
        n as f32 / total, pick(0.5), pick(0.9), pick(0.99), pick(1.0));
}

unsafe fn cpu_ms(process: HANDLE) -> f64 {
    let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
    GetProcessTimes(process, &mut c, &mut e, &mut k, &mut u);
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
    t(k) + t(u)
}

unsafe fn load(log: &mut String, name: &str, process: HANDLE, moving: bool) {
    let (c0, t0) = (cpu_ms(process), Instant::now());
    if moving {
        slide(3000);
    } else {
        pump(3000);
    }
    let used = cpu_ms(process) - c0;
    say!(log, "cpu, {name}: {:.0}% of one core", used / (t0.elapsed().as_secs_f64() * 1000.0) * 100.0);
}

// ------------------------------------------------------------- the hand

unsafe fn point(island: HWND, x: i32, y: i32) {
    SetCursorPos(x, y);
    pump(30);
    PostMessageW(island, WM_MOUSEMOVE, 0, 0);
}

unsafe fn click(island: HWND, x: i32, y: i32) {
    point(island, x, y);
    pump(60);
    PostMessageW(island, WM_LBUTTONDOWN, 1, 0);
    pump(40);
    PostMessageW(island, WM_LBUTTONUP, 0, 0);
}

unsafe fn hotkey(island: HWND) {
    PostMessageW(island, WM_HOTKEY, 1, 0);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (exe, dir) = (args[1].clone(), args[2].clone());
    std::fs::create_dir_all(&dir).unwrap();
    let mut log = String::new();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        say!(log, "screen {sw}x{sh}, dpi {}", GetDpiForSystem());

        let cls = w("probeBg");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(bg_proc);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = cls.as_ptr();
        RegisterClassExW(&wc);
        // not the whole screen: that would look like a full screen game, and the island would hide
        let bg = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, cls.as_ptr(), w("probe").as_ptr(), WS_POPUP, 0, 0, sw, sh - 60, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        BG.store(bg as isize, Ordering::Relaxed);
        ShowWindow(bg, SW_SHOW);
        repaint();
        pump(800);

        let view = Area { x: (sw / 2 - 400).max(0), y: 0, w: 800.min(sw), h: 560.min(sh) };
        shot(&dir, "00-background", view);

        let mut child = Command::new(&exe).spawn().expect("start the program");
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
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(island, &mut r);
        say!(log, "island window: {},{} {}x{}", r.left, r.top, r.right - r.left, r.bottom - r.top);

        // the pill
        shot(&dir, "01-pill", view);
        OFFSET.fetch_add(100, Ordering::Relaxed);
        repaint();
        pump(700);
        shot(&dir, "02-pill-background-moved", view);

        // with a still background nothing may drift (the glass photographing itself does)
        let pill = Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top };
        let first = grab(pill);
        pump(2500);
        let (mean, share) = differ(&first, &grab(pill));
        say!(log, "pill over a still background, 2.5 s apart: mean difference {mean:.2}, {share:.1}% of pixels changed");
        load(&mut log, "pill, still background", process, false);
        load(&mut log, "pill, moving background", process, true);
        // a spot inside the pill: it changes only when the island draws a new picture of what is under it
        let inner = Area { x: sw / 2 - 40, y: 14, w: 80, h: 22 };
        watch(&mut log, "pill glass, moving background", inner, 2500, true);

        // the panel: tab places are computed the way the program computes them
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
        let tab_y = 40;

        point(island, 40, sh - 100);
        hotkey(island);
        pump(90);
        shot(&dir, "03-opening", view);
        pump(1500);
        point(island, sw / 2, 300);
        pump(500);
        shot(&dir, "04-music", view);

        click(island, tabs[7], tab_y);
        point(island, sw / 2, 300);
        pump(1200);
        shot(&dir, "05-shelf", view);
        OFFSET.fetch_add(100, Ordering::Relaxed);
        repaint();
        pump(700);
        shot(&dir, "06-shelf-background-moved", view);
        let panel = Area { x: sw / 2 - 310, y: 70, w: 620, h: 440 };
        let first = grab(panel);
        pump(2500);
        let (mean, share) = differ(&first, &grab(panel));
        say!(log, "panel over a still background, 2.5 s apart: mean difference {mean:.2}, {share:.1}% of pixels changed");
        load(&mut log, "panel, still background", process, false);
        load(&mut log, "panel, moving background", process, true);
        watch(&mut log, "panel glass, moving background", Area { x: sw / 2 - 100, y: 420, w: 200, h: 60 }, 2500, true);

        click(island, tabs[3], tab_y);
        point(island, sw / 2, 300);
        watch(&mut log, "system tab, placeholders (still background)", panel, 700, false);
        shot(&dir, "07-system-early", view);
        pump(2000);
        shot(&dir, "08-system", view);

        click(island, tabs[0], tab_y);
        pump(300);
        click(island, tabs[3], tab_y);
        pump(60);
        shot(&dir, "09-system-again", view);

        click(island, tabs[8], tab_y);
        point(island, sw / 2, 300);
        pump(1200);
        shot(&dir, "10-look", view);

        hotkey(island);
        pump(120);
        shot(&dir, "11-closing", view);
        point(island, 40, sh - 100);
        pump(2500);
        shot(&dir, "12-pill-after", view);

        // open and close a few times: the program writes the frame rate of each movement to its log
        for _ in 0..3 {
            hotkey(island);
            pump(900);
            hotkey(island);
            pump(900);
        }

        let gone = child.try_wait().expect("wait");
        say!(log, "the program {}", match gone { Some(s) => format!("ended by itself: {s}"), None => "was still running at the end".into() });
        let _ = child.kill();
        let _ = child.wait();
        CloseHandle(process);
    }
    let own = std::env::var("LOCALAPPDATA").map(|d| format!("{d}\\DynamicIslandRs\\log.txt")).unwrap();
    let own = std::fs::read_to_string(own).unwrap_or_else(|e| format!("no log: {e}"));
    say!(log, "---- log.txt of the program ----\n{own}");
    std::fs::write(format!("{dir}/report.txt"), log).unwrap();
}
