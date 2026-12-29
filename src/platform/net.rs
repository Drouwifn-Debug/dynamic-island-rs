//! The internet (lyrics, icons of sites, weather): WinHTTP (it is part of Windows, so no extra libraries), and the thread that does the lookups.

use super::MediaMsg;
use dynamic_island::lyrics::{resolve, LyrRequest, LyrResult, LyrState};
use dynamic_island::media::{decode_cover, deezer_cover, itunes_cover, Cover};
use dynamic_island::weather::{search_city, url_encode, CityRequest, CityResult, Net, Resolver, WxRequest, WxResult};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// One HTTPS connection to one server.
struct Http {
    session: *mut c_void,
    connect: *mut c_void,
}

impl Http {
    fn new(host: &str) -> Result<Http, String> {
        unsafe {
            let agent = wz(concat!("DynamicIslandRs/", env!("CARGO_PKG_VERSION"), " (https://github.com/Drouwifn-Debug/dynamic-island-rs)"));
            let mut session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
            if session.is_null() {
                // older Windows: the proxy of the system
                session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0);
            }
            if session.is_null() {
                return Err("WinHttpOpen failed".into());
            }
            WinHttpSetTimeouts(session, 5000, 6000, 8000, 10000);
            let h = wz(host);
            let connect = WinHttpConnect(session, h.as_ptr(), 443, 0);
            if connect.is_null() {
                WinHttpCloseHandle(session);
                return Err("WinHttpConnect failed".into());
            }
            Ok(Http { session, connect })
        }
    }

    /// GET `path` (with the query); the body of the answer as text.
    fn get(&self, path: &str) -> Result<String, String> {
        self.get_raw(path, "application/json").map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// GET `path`; the body of the answer as it is.
    fn get_raw(&self, path: &str, accept: &str) -> Result<Vec<u8>, String> {
        unsafe {
            let verb = wz("GET");
            let p = wz(path);
            let req = WinHttpOpenRequest(self.connect, verb.as_ptr(), p.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE);
            if req.is_null() {
                return Err("WinHttpOpenRequest failed".into());
            }
            let r = self.exchange(req, accept);
            WinHttpCloseHandle(req);
            r
        }
    }

    unsafe fn exchange(&self, req: *mut c_void, accept: &str) -> Result<Vec<u8>, String> {
        let hdr = wz(&format!("Accept: {}\r\n", accept));
        if WinHttpSendRequest(req, hdr.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 {
            return Err(format!("send failed (error {})", GetLastError()));
        }
        if WinHttpReceiveResponse(req, null_mut()) == 0 {
            return Err(format!("no answer (error {})", GetLastError()));
        }
        let mut code: u32 = 0;
        let mut size: u32 = 4;
        if WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut code as *mut u32 as *mut c_void, &mut size, null_mut()) == 0 {
            return Err("no status".into());
        }
        if code != 200 {
            return Err(format!("HTTP {}", code));
        }
        let mut body: Vec<u8> = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 {
                return Err("read failed".into());
            }
            if avail == 0 {
                break;
            }
            let at = body.len();
            body.resize(at + avail as usize, 0);
            let mut got: u32 = 0;
            if WinHttpReadData(req, body.as_mut_ptr().add(at) as *mut c_void, avail, &mut got) == 0 {
                return Err("read failed".into());
            }
            body.truncate(at + got as usize);
            if body.len() > 6_000_000 {
                return Err("answer too big".into());
            }
        }
        Ok(body)
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.connect);
            WinHttpCloseHandle(self.session);
        }
    }
}

/// The thread of the calendar by link: gets the link, downloads the .ics, sends the text to the window.
/// The link is a secret of the user: it is never written to the log.
pub fn spawn_ics(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<String>) {
    let _ = std::thread::Builder::new().name("calendar".into()).spawn(move || {
        while let Ok(mut url) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                url = n;
            }
            let res = match dynamic_island::ics::split_url(&url) {
                Some((host, path)) => Http::new(&host).and_then(|h| h.get_raw(&path, "text/calendar")),
                None => Err("not an https link".to_string()),
            };
            let text = match res {
                Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
                Err(e) => {
                    super::log(&format!("calendar: {}", e));
                    None
                }
            };
            if tx.send(MediaMsg::Ics(url, text)).is_err() {
                break;
            }
            unsafe {
                PostMessageW(hwnd as _, msg, 0, 0);
            }
        }
    });
}

/// The thread of the lyrics: gets requests, asks lrclib.net, sends the answer to the window.
pub fn spawn(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<LyrRequest>) {
    let _ = std::thread::Builder::new().name("lyrics".into()).spawn(move || {
        let mut http: Option<Http> = None;
        while let Ok(mut req) = rx.recv() {
            // only the newest question matters
            while let Ok(n) = rx.try_recv() {
                req = n;
            }
            if http.is_none() {
                match Http::new("lrclib.net") {
                    Ok(h) => http = Some(h),
                    Err(e) => super::log(&format!("lyrics: {}", e)),
                }
            }
            let t0 = std::time::Instant::now();
            let res = match &http {
                Some(h) => {
                    let mut last_err = String::new();
                    let r = resolve(&req, &mut |q| {
                        let r = h.get(q);
                        if let Err(e) = &r {
                            last_err = e.clone();
                        }
                        r
                    });
                    if r.state == LyrState::Err {
                        super::log(&format!("lyrics: the internet did not answer ({})", last_err));
                    }
                    r
                }
                None => LyrResult::bare(&req.key, LyrState::Err),
            };
            if res.state == LyrState::Err {
                // a broken connection is made again next time
                http = None;
            }
            super::log(&format!("lyrics: '{} - {}' -> {:?}{} in {:.0} ms", req.artist, req.title, res.state, if res.state == LyrState::Ok { format!(", {} lines{}", res.texts.len(), if res.synced { ", synced" } else { "" }) } else { String::new() }, t0.elapsed().as_secs_f32() * 1000.0));
            if tx.send(MediaMsg::Lyrics(res)).is_ok() {
                unsafe {
                    PostMessageW(hwnd as _, msg, 0, 0);
                }
            }
        }
    });
}

/// The thread of the small pictures of sites (the tab "Сайты"): gets a host, fetches its icon from the favicon service of
/// Google (the same one the old island used), decodes it and sends it to the window. One host after another.
pub fn spawn_icons(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<String>) {
    let _ = std::thread::Builder::new().name("favicons".into()).spawn(move || {
        let mut http: Option<Http> = None;
        while let Ok(host) = rx.recv() {
            if http.is_none() {
                match Http::new("www.google.com") {
                    Ok(h) => http = Some(h),
                    Err(e) => super::log(&format!("favicon: {}", e)),
                }
            }
            let t0 = std::time::Instant::now();
            let img = match &http {
                Some(h) => match h.get_raw(&format!("/s2/favicons?domain={}&sz=64", url_encode(&host)), "image/png,image/*") {
                    Ok(bytes) => match image::load_from_memory(&bytes) {
                        Ok(i) => {
                            let i = i.to_rgba8();
                            let (w, h) = (i.width(), i.height());
                            Some((w, h, i.into_raw()))
                        }
                        Err(e) => {
                            super::log(&format!("favicon: {} is not a picture ({})", host, e));
                            None
                        }
                    },
                    Err(e) => {
                        super::log(&format!("favicon: {} -> {}", host, e));
                        // a broken connection is made again next time
                        http = None;
                        None
                    }
                },
                None => None,
            };
            super::log(&format!("favicon: {} -> {} in {:.0} ms", host, if img.is_some() { "ok" } else { "none" }, t0.elapsed().as_secs_f32() * 1000.0));
            if tx.send(MediaMsg::Favicon(host, img)).is_ok() {
                unsafe {
                    PostMessageW(hwnd as _, msg, 0, 0);
                }
            }
        }
    });
}

/// The thread that looks for the cover of a track on the internet when the player gives none (at Deezer, then at iTunes),
/// as the old island did. Only the newest track matters.
pub fn spawn_covers(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<(String, String)>) {
    let _ = std::thread::Builder::new().name("covers".into()).spawn(move || {
        while let Ok(mut req) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                req = n;
            }
            let (title, artist) = req;
            let t0 = std::time::Instant::now();
            let cover = find_cover(&title, &artist);
            super::log(&format!("cover: '{} - {}' -> {} in {:.0} ms", artist, title, if cover.is_some() { "ok" } else { "none" }, t0.elapsed().as_secs_f32() * 1000.0));
            if let Some(c) = cover {
                if tx.send(MediaMsg::NetCover(title, artist, c)).is_ok() {
                    unsafe {
                        PostMessageW(hwnd as _, msg, 0, 0);
                    }
                }
            }
        }
    });
}

fn find_cover(title: &str, artist: &str) -> Option<Cover> {
    let get = |host: &str, path: &str| Http::new(host).and_then(|h| h.get_raw(path, "*/*")).map_err(|e| super::log(&format!("cover: {} -> {}", host, e))).ok();
    let picture = |url: String| {
        let (host, path) = dynamic_island::ics::split_url(&url)?;
        decode_cover(&get(&host, &path)?)
    };
    let deezer = format!("/search?q={}&limit=1", url_encode(format!("{} {}", artist, title).trim()));
    if let Some(c) = get("api.deezer.com", &deezer).and_then(|b| deezer_cover(&String::from_utf8_lossy(&b))).and_then(picture) {
        return Some(c);
    }
    let itunes = format!("/search?term={}&limit=1", url_encode(format!("{} {}", title, artist).trim()));
    get("itunes.apple.com", &itunes).and_then(|b| itunes_cover(&String::from_utf8_lossy(&b))).and_then(picture)
}

/// One connection per server, kept between questions.
#[derive(Default)]
struct Conns(HashMap<String, Http>);

impl Net for Conns {
    fn get(&mut self, host: &str, path: &str) -> Result<String, String> {
        // a kept connection may have been closed by the server: then one more try with a new one
        if let Some(h) = self.0.get(host) {
            match h.get(path) {
                Ok(b) => return Ok(b),
                Err(e) => {
                    self.0.remove(host);
                    if e.starts_with("HTTP ") {
                        return Err(e);
                    }
                }
            }
        }
        let h = Http::new(host)?;
        let r = h.get(path);
        if r.is_ok() {
            self.0.insert(host.to_string(), h);
        }
        r
    }

    fn log(&mut self, msg: &str) {
        super::log(&format!("weather: {}", msg));
    }
}

/// The thread of the forecast (the tab "Погода"). Only the newest question matters.
pub fn spawn_weather(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<WxRequest>) {
    let _ = std::thread::Builder::new().name("weather".into()).spawn(move || {
        let mut net = Conns::default();
        let mut resolver = Resolver::new();
        while let Ok(mut req) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                req = n;
            }
            let t0 = std::time::Instant::now();
            let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let forecast = resolver.weather(&req, now_ms, &mut net);
            super::log(&format!("weather: {} -> {} in {:.0} ms", req.key, if forecast.is_some() { "ok" } else { "none" }, t0.elapsed().as_secs_f32() * 1000.0));
            if tx.send(MediaMsg::Weather(WxResult { seq: req.seq, key: req.key, forecast })).is_ok() {
                unsafe {
                    PostMessageW(hwnd as _, msg, 0, 0);
                }
            }
        }
    });
}

/// The thread of the city search (its own, so that typing never waits for a slow forecast).
pub fn spawn_cities(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<CityRequest>) {
    let _ = std::thread::Builder::new().name("cities".into()).spawn(move || {
        let mut net = Conns::default();
        while let Ok(mut req) = rx.recv() {
            while let Ok(n) = rx.try_recv() {
                req = n;
            }
            let res = match search_city(&req.q, &mut net) {
                Ok(items) => CityResult { id: req.id, ok: true, items },
                Err(e) => {
                    super::log(&format!("cities: {}", e));
                    CityResult { id: req.id, ok: false, items: Vec::new() }
                }
            };
            super::log(&format!("cities: {} found", res.items.len()));
            if tx.send(MediaMsg::Cities(res)).is_ok() {
                unsafe {
                    PostMessageW(hwnd as _, msg, 0, 0);
                }
            }
        }
    });
}
