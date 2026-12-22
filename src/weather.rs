//! Weather for the "Погода" tab: what the forecast looks like, how the answers of the internet are read (open-meteo, with
//! wttr.in as the second source, the place of the person found by the IP address, the search of a city by name). Platform
//! independent: the network is a trait the caller gives, so everything here is tested with made up answers.
//! The sources, the words and the numbers come from `Net.ps1` of the PowerShell island.

use crate::calendar::{days_from_civil, weekday_of_day};
use serde_json::Value;

// ---------------------------------------------------------------------------------------------------------- icons

/// The nine pictures of the weather (stroke icons on a 24 x 24 grid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WxIcon {
    Sun,
    Moon,
    PCloud,
    Cloud,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

impl WxIcon {
    pub const ALL: [WxIcon; 9] = [WxIcon::Sun, WxIcon::Moon, WxIcon::PCloud, WxIcon::Cloud, WxIcon::Fog, WxIcon::Drizzle, WxIcon::Rain, WxIcon::Snow, WxIcon::Storm];

    /// SVG path data on the 24 x 24 grid.
    pub fn path(self) -> &'static str {
        match self {
            WxIcon::Sun => "M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z M12 1v2 M12 21v2 M4.22 4.22l1.42 1.42 M18.36 18.36l1.42 1.42 M1 12h2 M21 12h2 M4.22 19.78l1.42-1.42 M18.36 5.64l1.42-1.42",
            WxIcon::Moon => "M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z",
            WxIcon::PCloud => "M12 2v2 M4.93 4.93l1.41 1.41 M20 12h2 M19.07 4.93l-1.41 1.41 M15.947 12.65a4 4 0 0 0-5.925-4.128 M13 22H7a5 5 0 1 1 4.9-6H13a3 3 0 0 1 0 6z",
            WxIcon::Cloud => "M18 10h-1.26A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10z",
            WxIcon::Fog => "M9.59 4.59A2 2 0 1 1 11 8H2 M12.59 19.41A2 2 0 1 0 14 16H2 M17.73 7.73A2.5 2.5 0 1 1 19.5 12H2",
            WxIcon::Drizzle => "M8 19v2 M8 13v2 M16 19v2 M16 13v2 M12 21v2 M12 15v2 M20 16.58A5 5 0 0 0 18 7h-1.26A8 8 0 1 0 4 15.25",
            WxIcon::Rain => "M16 13v8 M8 13v8 M12 15v8 M20 16.58A5 5 0 0 0 18 7h-1.26A8 8 0 1 0 4 15.25",
            WxIcon::Snow => "M20 17.58A5 5 0 0 0 18 8h-1.26A8 8 0 1 0 4 16.25 M8 16h.01 M8 20h.01 M12 18h.01 M12 22h.01 M16 16h.01 M16 20h.01",
            WxIcon::Storm => "M19 16.9A5 5 0 0 0 18 7h-1.26a8 8 0 1 0-11.62 9 M13 11l-4 6h6l-4 6",
        }
    }

    /// The colour of the lines.
    pub fn colour(self) -> [u8; 3] {
        match self {
            WxIcon::Sun => [0xFF, 0xD6, 0x0A],
            WxIcon::Moon => [0xD8, 0xDB, 0xFF],
            WxIcon::PCloud => [0xEA, 0xF2, 0xFF],
            WxIcon::Cloud => [0xD7, 0xE3, 0xF5],
            WxIcon::Fog => [0xC9, 0xD2, 0xDC],
            WxIcon::Drizzle => [0x9A, 0xCB, 0xFF],
            WxIcon::Rain => [0x7C, 0xC4, 0xFF],
            WxIcon::Snow => [0xE3, 0xF3, 0xFF],
            WxIcon::Storm => [0xFF, 0xE0, 0x66],
        }
    }

    /// The words for a picture (when the source gives only a picture).
    pub fn text(self) -> &'static str {
        match self {
            WxIcon::Sun | WxIcon::Moon => "Ясно",
            WxIcon::PCloud => "Переменная облачность",
            WxIcon::Fog => "Туман",
            WxIcon::Drizzle => "Морось",
            WxIcon::Rain => "Дождь",
            WxIcon::Snow => "Снег",
            WxIcon::Storm => "Гроза",
            WxIcon::Cloud => "Облачно",
        }
    }
}

/// The weather code of open-meteo (WMO) -> the picture.
pub fn wmo_icon(c: i32, day: bool) -> WxIcon {
    match c {
        0 | 1 => {
            if day {
                WxIcon::Sun
            } else {
                WxIcon::Moon
            }
        }
        2 => WxIcon::PCloud,
        3 => WxIcon::Cloud,
        45 | 48 => WxIcon::Fog,
        51..=57 => WxIcon::Drizzle,
        61..=67 | 80..=82 => WxIcon::Rain,
        71..=77 | 85 | 86 => WxIcon::Snow,
        c if c >= 95 => WxIcon::Storm,
        _ => WxIcon::Cloud,
    }
}

/// The weather code of open-meteo (WMO) -> the words.
pub fn wmo_text(c: i32) -> &'static str {
    match c {
        0 => "Ясно",
        1 => "Малооблачно",
        2 => "Переменная облачность",
        3 => "Пасмурно",
        45 | 48 => "Туман",
        51..=57 => "Морось",
        61..=67 => "Дождь",
        80..=82 => "Ливень",
        71..=77 => "Снег",
        85 | 86 => "Снегопад",
        c if c >= 95 => "Гроза",
        _ => "Облачно",
    }
}

/// The weather code of wttr.in (WorldWeatherOnline) -> the picture.
pub fn wwo_icon(c: i32) -> WxIcon {
    match c {
        113 => WxIcon::Sun,
        116 => WxIcon::PCloud,
        119 | 122 => WxIcon::Cloud,
        143 | 248 | 260 => WxIcon::Fog,
        200 | 386 | 389 | 392 | 395 => WxIcon::Storm,
        179 | 182 | 185 | 227 | 230 | 317 | 320 | 323 | 326 | 329 | 332 | 335 | 338 | 350 | 368 | 371 | 374 | 377 => WxIcon::Snow,
        263 | 266 | 281 | 284 => WxIcon::Drizzle,
        _ => WxIcon::Rain,
    }
}

// ------------------------------------------------------------------------------------------------------ the forecast

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    /// "Сейчас" or "16:00"
    pub t: String,
    pub icon: WxIcon,
    pub v: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// "Сегодня", "Завтра", "Пт"
    pub d: String,
    pub icon: WxIcon,
    pub hi: i32,
    pub lo: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    /// the same key as in the request
    pub key: String,
    pub city: String,
    pub lat: f64,
    pub lon: f64,
    /// when it arrived (the clock of the interface, in ms; the interface fills it in)
    pub at: i64,
    pub temp: i32,
    pub feels: i32,
    pub hum: i32,
    /// km/h
    pub wind: i32,
    /// mm of mercury
    pub press: i32,
    pub uv: f64,
    /// the chance of rain today in %, -1 = the source does not say
    pub rain_p: i32,
    pub cond: String,
    pub icon: WxIcon,
    /// "07:41", or "" if unknown
    pub sunrise: String,
    pub sunset: String,
    pub hi: i32,
    pub lo: i32,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

/// What the interface asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct WxRequest {
    pub seq: u32,
    /// "auto" (the place found by the IP address) or "c:" and the name of a saved city in small letters
    pub key: String,
    pub auto: bool,
    pub name: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

/// The answer: `None` = no source gave anything.
#[derive(Clone, Debug)]
pub struct WxResult {
    pub seq: u32,
    pub key: String,
    pub forecast: Option<Forecast>,
}

/// A place found by the name of a city.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// "Татарстан, Россия"
    pub sub: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CityRequest {
    pub id: u32,
    pub q: String,
}

#[derive(Clone, Debug)]
pub struct CityResult {
    pub id: u32,
    pub ok: bool,
    pub items: Vec<Found>,
}

// ---------------------------------------------------------------------------------------------------------- reading

/// Round like .NET does (halves go to the even number): the old island showed 2.5 as 2 and 3.5 as 4.
pub fn round_i(x: f64) -> i32 {
    x.round_ties_even() as i32
}

/// "0.####": up to four digits after the point, no zeros at the end.
pub fn coord_text(v: f64) -> String {
    let t = format!("{:.4}", v);
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" || t.is_empty() {
        "0".into()
    } else {
        t.to_string()
    }
}

/// Everything but letters, digits and "-._~" as %XX (like `EscapeDataString`).
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn int(v: &Value) -> Option<i32> {
    num(v).map(round_i)
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// "2026-12-21" -> the number of the day.
fn day_number(s: &str) -> Option<i64> {
    let mut it = s.get(..10)?.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// "Сегодня", "Завтра", then the short name of the weekday ("Пт").
fn day_name(day: i64, i: usize) -> String {
    match i {
        0 => "Сегодня".into(),
        1 => "Завтра".into(),
        _ => ["Вс", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"][weekday_of_day(day) as usize].into(),
    }
}

/// An open-meteo answer -> the forecast. `None` if it is not what was asked for.
pub fn parse_open_meteo(body: &str, key: &str, city: &str, lat: f64, lon: f64) -> Option<Forecast> {
    let w: Value = serde_json::from_str(body).ok()?;
    let cur = w.get("current")?;
    let daily = w.get("daily")?;
    let hourly = w.get("hourly")?;
    let dtimes = daily.get("time")?.as_array()?;
    let dcode = daily.get("weather_code")?.as_array()?;
    let dmax = daily.get("temperature_2m_max")?.as_array()?;
    let dmin = daily.get("temperature_2m_min")?.as_array()?;
    let mut days = Vec::new();
    for d in 0..5 {
        let n = day_number(dtimes.get(d)?.as_str()?)?;
        days.push(Day { d: day_name(n, d), icon: wmo_icon(int(dcode.get(d)?)?, true), hi: int(dmax.get(d)?)?, lo: int(dmin.get(d)?)? });
    }
    // the next hours, every second one: this hour, +2, +4 ... +14
    let htimes = hourly.get("time")?.as_array()?;
    let hcode = hourly.get("weather_code").and_then(|v| v.as_array());
    let hday = hourly.get("is_day").and_then(|v| v.as_array());
    let htemp = hourly.get("temperature_2m")?.as_array()?;
    let ct = cur.get("time")?.as_str()?.get(..13)?.to_string();
    let i0 = htimes.iter().position(|t| t.as_str().map(|s| s.starts_with(&ct)).unwrap_or(false)).unwrap_or(0);
    let mut hours = Vec::new();
    for k in 0..8 {
        let ix = i0 + 2 * k;
        if ix >= htimes.len() {
            break;
        }
        let lab = if k == 0 { "Сейчас".to_string() } else { htimes[ix].as_str().and_then(|s| s.get(11..16)).unwrap_or("").to_string() };
        let code = hcode.and_then(|a| a.get(ix)).and_then(int).unwrap_or(0);
        let day = hday.and_then(|a| a.get(ix)).and_then(int).unwrap_or(0) == 1;
        let v = htemp.get(ix).and_then(int).unwrap_or(0);
        hours.push(Hour { t: lab, icon: wmo_icon(code, day), v });
    }
    let code = int(cur.get("weather_code")?)?;
    let rain_p = daily.get("precipitation_probability_max").and_then(|a| a.get(0)).and_then(int).unwrap_or(0);
    let uv = daily.get("uv_index_max").and_then(|a| a.get(0)).and_then(num).unwrap_or(0.0);
    let clock = |name: &str| daily.get(name).and_then(|a| a.get(0)).and_then(|v| v.as_str()).and_then(|s| s.get(11..16)).unwrap_or("").to_string();
    Some(Forecast {
        key: key.to_string(),
        city: city.to_string(),
        lat,
        lon,
        at: 0,
        temp: int(cur.get("temperature_2m")?)?,
        feels: int(cur.get("apparent_temperature")?)?,
        hum: int(cur.get("relative_humidity_2m")?)?,
        wind: int(cur.get("wind_speed_10m")?)?,
        press: round_i(num(cur.get("pressure_msl")?)? * 0.75006),
        uv,
        rain_p,
        cond: wmo_text(code).to_string(),
        icon: wmo_icon(code, int(cur.get("is_day")?)? == 1),
        sunrise: clock("sunrise"),
        sunset: clock("sunset"),
        hi: int(dmax.first()?)?,
        lo: int(dmin.first()?)?,
        hours,
        days,
    })
}

/// "08:45 AM" -> "08:45", "12:05 PM" -> "12:05", "7:30 PM" -> "19:30".
fn clock_24(s: &str) -> Option<String> {
    let s = s.trim();
    let (hm, ap) = s.rsplit_once(' ')?;
    let (h, m) = hm.split_once(':')?;
    let mut h: i32 = h.trim().parse().ok()?;
    let m: i32 = m.trim().parse().ok()?;
    match ap.trim().to_ascii_uppercase().as_str() {
        "AM" => {
            if h == 12 {
                h = 0;
            }
        }
        "PM" => {
            if h < 12 {
                h += 12;
            }
        }
        _ => return None,
    }
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(format!("{:02}:{:02}", h, m))
}

/// "2026-12-21 02:15 PM" -> minutes since 1970 (local time of the place).
fn obs_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let day = day_number(s)?;
    let clock = clock_24(s.get(10..)?)?;
    let (h, m) = clock.split_once(':')?;
    Some(day * 1440 + h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
}

/// A wttr.in answer (j1) -> the forecast: today and two more days, the hours go every three hours.
pub fn parse_wttr(body: &str, key: &str, city: &str, lat: f64, lon: f64) -> Option<Forecast> {
    let w: Value = serde_json::from_str(body).ok()?;
    let cc = w.get("current_condition")?.get(0)?;
    let wd = w.get("weather")?.as_array()?;
    let mut days = Vec::new();
    for d in 0..3 {
        let e = wd.get(d)?;
        let n = day_number(e.get("date")?.as_str()?)?;
        let code = int(e.get("hourly")?.get(4)?.get("weatherCode")?)?;
        days.push(Day { d: day_name(n, d), icon: wwo_icon(code), hi: int(e.get("maxtempC")?)?, lo: int(e.get("mintempC")?)? });
    }
    let now_loc = cc.get("localObsDateTime").and_then(|v| v.as_str()).and_then(obs_time);
    let mut hours = Vec::new();
    if let Some(now_loc) = now_loc {
        // every slot of the three days that has not passed more than 100 minutes ago
        let from = now_loc - 100;
        let mut k = 0;
        'all: for d in 0..3 {
            let day0 = day_number(wd[d].get("date")?.as_str()?)?;
            for e in wd[d].get("hourly").and_then(|v| v.as_array()).into_iter().flatten() {
                let hh = (int(e.get("time")?)? / 100) as i64;
                let at = day0 * 1440 + hh * 60;
                if at < from {
                    continue;
                }
                if k >= 8 {
                    break 'all;
                }
                let mut ic = wwo_icon(int(e.get("weatherCode")?)?);
                if ic == WxIcon::Sun && (hh < 6 || hh >= 20) {
                    ic = WxIcon::Moon;
                }
                let lab = if k == 0 { "Сейчас".to_string() } else { format!("{:02}:00", hh) };
                hours.push(Hour { t: lab, icon: ic, v: int(e.get("tempC")?)? });
                k += 1;
            }
        }
    }
    let ast = wd.first().and_then(|d| d.get("astronomy")).and_then(|a| a.get(0));
    let sunrise = ast.and_then(|a| a.get("sunrise")).and_then(|v| v.as_str()).and_then(clock_24).unwrap_or_default();
    let sunset = ast.and_then(|a| a.get("sunset")).and_then(|v| v.as_str()).and_then(clock_24).unwrap_or_default();
    let mut ik = wwo_icon(int(cc.get("weatherCode")?)?);
    let hour_now = now_loc.map(|m| (m.rem_euclid(1440) / 60) as i32);
    if let (WxIcon::Sun, Some(h)) = (ik, hour_now) {
        if h < 6 || h >= 20 {
            ik = WxIcon::Moon;
        }
    }
    Some(Forecast {
        key: key.to_string(),
        city: city.to_string(),
        lat,
        lon,
        at: 0,
        temp: int(cc.get("temp_C")?)?,
        feels: int(cc.get("FeelsLikeC")?)?,
        hum: int(cc.get("humidity")?)?,
        wind: int(cc.get("windspeedKmph")?)?,
        press: round_i(num(cc.get("pressure")?)? * 0.75006),
        uv: cc.get("uvIndex").and_then(num).unwrap_or(0.0),
        rain_p: -1,
        cond: ik.text().to_string(),
        icon: ik,
        sunrise,
        sunset,
        hi: int(wd.first()?.get("maxtempC")?)?,
        lo: int(wd.first()?.get("mintempC")?)?,
        hours,
        days,
    })
}

/// A geocoder answer of open-meteo -> places.
pub fn parse_geocoding(body: &str) -> Option<Vec<Found>> {
    let v: Value = serde_json::from_str(body).ok()?;
    let mut out = Vec::new();
    for x in v.get("results").and_then(|r| r.as_array()).into_iter().flatten() {
        let name = text(x.get("name").unwrap_or(&Value::Null));
        let (Some(lat), Some(lon)) = (x.get("latitude").and_then(num), x.get("longitude").and_then(num)) else { continue };
        if name.is_empty() {
            continue;
        }
        let sub: Vec<String> = ["admin1", "country"].iter().map(|k| text(x.get(*k).unwrap_or(&Value::Null))).filter(|s| !s.is_empty()).collect();
        out.push(Found { name, sub: sub.join(", "), lat, lon });
    }
    Some(out)
}

/// An answer of OpenStreetMap Nominatim -> places.
pub fn parse_nominatim(body: &str) -> Option<Vec<Found>> {
    let v: Value = serde_json::from_str(body).ok()?;
    let mut out = Vec::new();
    for x in v.as_array()? {
        let mut name = text(x.get("name").unwrap_or(&Value::Null));
        if name.is_empty() {
            name = text(x.get("display_name").unwrap_or(&Value::Null)).split(',').next().unwrap_or("").trim().to_string();
        }
        if name.is_empty() {
            continue;
        }
        let (Some(lat), Some(lon)) = (x.get("lat").and_then(num), x.get("lon").and_then(num)) else { continue };
        let sub: Vec<String> = ["state", "country"].iter().map(|k| text(x.get("address").and_then(|a| a.get(*k)).unwrap_or(&Value::Null))).filter(|s| !s.is_empty()).collect();
        out.push(Found { name, sub: sub.join(", "), lat, lon });
    }
    Some(out)
}

/// A place found by the IP address: ipwho.is and ipapi.co say the same thing in the same words.
fn parse_ip_place(body: &str) -> Option<(f64, f64, String)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let lat = v.get("latitude").and_then(num)?;
    let lon = v.get("longitude").and_then(num)?;
    // (0, 0) is "unknown"
    if lat == 0.0 && lon == 0.0 {
        return None;
    }
    Some((lat, lon, text(v.get("city").unwrap_or(&Value::Null))))
}

// ------------------------------------------------------------------------------------------------------ the internet

/// What the resolver needs from the outside: one GET of `https://host/path` (the body as text) and a place for the log.
pub trait Net {
    fn get(&mut self, host: &str, path: &str) -> Result<String, String>;
    fn log(&mut self, _msg: &str) {}
}

#[derive(Clone, Debug)]
struct AutoGeo {
    lat: f64,
    lon: f64,
    city: String,
    at: i64,
}

/// How long the place found by the IP address is kept (a VPN or a trip changes it).
const AUTO_KEEP_MS: i64 = 30 * 60 * 1000;

/// Asks the sources one after another. It keeps the place of the person for half an hour.
#[derive(Default)]
pub struct Resolver {
    auto: Option<AutoGeo>,
}

impl Resolver {
    pub fn new() -> Resolver {
        Resolver { auto: None }
    }

    fn auto_geo(&mut self, net: &mut dyn Net, now_ms: i64) -> Option<(f64, f64, String)> {
        if let Some(a) = &self.auto {
            let age = now_ms - a.at;
            if (0..AUTO_KEEP_MS).contains(&age) {
                return Some((a.lat, a.lon, a.city.clone()));
            }
        }
        for (host, path) in [("ipwho.is", "/?lang=ru"), ("ipapi.co", "/json/")] {
            match net.get(host, path) {
                Ok(b) => {
                    if let Some((lat, lon, city)) = parse_ip_place(&b) {
                        self.auto = Some(AutoGeo { lat, lon, city: city.clone(), at: now_ms });
                        return Some((lat, lon, city));
                    }
                    net.log(&format!("{} gave no place", host));
                }
                Err(e) => net.log(&format!("{} failed: {}", host, e)),
            }
        }
        self.auto.as_ref().map(|a| (a.lat, a.lon, a.city.clone()))
    }

    /// The forecast for a request, `None` if no source gave one.
    pub fn weather(&mut self, req: &WxRequest, now_ms: i64, net: &mut dyn Net) -> Option<Forecast> {
        let (lat, lon, city) = if req.auto {
            self.auto_geo(net, now_ms)?
        } else if let (Some(la), Some(lo)) = (req.lat, req.lon) {
            (la, lo, req.name.clone())
        } else {
            // a saved city without a place (it came from an older island): the first found place of that name
            let first = search_city(&req.name, net).ok().and_then(|v| v.into_iter().next());
            let f = match first {
                Some(f) => f,
                None => {
                    net.log("geocode failed");
                    return None;
                }
            };
            (f.lat, f.lon, f.name)
        };
        let (la, lo) = (coord_text(lat), coord_text(lon));
        let path = format!(
            "/v1/forecast?latitude={}&longitude={}&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day,pressure_msl,precipitation&hourly=temperature_2m,weather_code,is_day,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max&timezone=auto&forecast_days=6&wind_speed_unit=kmh",
            la, lo
        );
        match net.get("api.open-meteo.com", &path) {
            Ok(b) => match parse_open_meteo(&b, &req.key, &city, lat, lon) {
                Some(f) => return Some(f),
                None => net.log("open-meteo: the answer is not a forecast"),
            },
            Err(e) => net.log(&format!("open-meteo failed: {}", e)),
        }
        // the second source: wttr.in
        match net.get("wttr.in", &format!("/{},{}?format=j1", la, lo)) {
            Ok(b) => match parse_wttr(&b, &req.key, &city, lat, lon) {
                Some(f) => return Some(f),
                None => net.log("wttr.in: the answer is not a forecast"),
            },
            Err(e) => net.log(&format!("wttr.in failed: {}", e)),
        }
        None
    }
}

/// The search of a city: open-meteo first, OpenStreetMap as the second source (when the first one is out of reach or knows
/// nothing). `Err` = no source could be asked.
pub fn search_city(q: &str, net: &mut dyn Net) -> Result<Vec<Found>, String> {
    let mut failed = false;
    match net.get("geocoding-api.open-meteo.com", &format!("/v1/search?name={}&count=6&language=ru&format=json", url_encode(q))) {
        Ok(b) => match parse_geocoding(&b) {
            Some(v) if !v.is_empty() => return Ok(v),
            Some(_) => {}
            None => failed = true,
        },
        Err(e) => {
            net.log(&format!("geocoding (open-meteo): {}", e));
            failed = true;
        }
    }
    let mut out = Vec::new();
    match net.get("nominatim.openstreetmap.org", &format!("/search?q={}&format=jsonv2&limit=6&addressdetails=1&accept-language=ru&featuretype=settlement", url_encode(q))) {
        Ok(b) => match parse_nominatim(&b) {
            Some(v) => {
                out = v;
                failed = false;
            }
            None => net.log("geocoding (nominatim): not understood"),
        },
        Err(e) => net.log(&format!("geocoding (nominatim): {}", e)),
    }
    if out.is_empty() && failed {
        return Err("city search unavailable".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------ words

/// "3 · умеренный" for the UV index.
pub fn uv_text(u: f64) -> String {
    let w = if u >= 8.0 {
        "очень высокий"
    } else if u >= 6.0 {
        "высокий"
    } else if u >= 3.0 {
        "умеренный"
    } else {
        "низкий"
    };
    format!("{} · {}", round_i(u), w)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made up internet: every host and path start has an answer or an error.
    #[derive(Default)]
    pub struct Fake {
        pub answers: Vec<(String, Result<String, String>)>,
        pub asked: Vec<String>,
        pub logs: Vec<String>,
    }

    impl Fake {
        pub fn on(mut self, prefix: &str, r: Result<&str, &str>) -> Fake {
            self.answers.push((prefix.to_string(), r.map(|s| s.to_string()).map_err(|e| e.to_string())));
            self
        }
    }

    impl Net for Fake {
        fn get(&mut self, host: &str, path: &str) -> Result<String, String> {
            let url = format!("{}{}", host, path);
            self.asked.push(url.clone());
            for (p, r) in &self.answers {
                if url.starts_with(p) {
                    return r.clone();
                }
            }
            Err("no route".into())
        }

        fn log(&mut self, msg: &str) {
            self.logs.push(msg.to_string());
        }
    }

    /// An answer of open-meteo for Friday 2026-12-18, 14:00 (shortened to what is read).
    pub fn open_meteo_body() -> String {
        let mut times = Vec::new();
        let mut temps = Vec::new();
        let mut codes = Vec::new();
        let mut days_flag = Vec::new();
        for day in 18..=19 {
            for h in 0..24 {
                times.push(format!("\"2026-12-{}T{:02}:00\"", day, h));
                temps.push(format!("{}.5", h - 5));
                codes.push(if h < 16 { "3" } else { "61" }.to_string());
                days_flag.push(if (8..17).contains(&h) { "1" } else { "0" }.to_string());
            }
        }
        format!(
            r#"{{"current":{{"time":"2026-12-18T14:00","temperature_2m":-3.5,"apparent_temperature":-8.2,"relative_humidity_2m":81,"weather_code":3,"wind_speed_10m":12.4,"is_day":1,"pressure_msl":1013.2,"precipitation":0.0}},
"hourly":{{"time":[{}],"temperature_2m":[{}],"weather_code":[{}],"is_day":[{}],"precipitation_probability":[]}},
"daily":{{"time":["2026-12-18","2026-12-19","2026-12-20","2026-12-21","2026-12-22","2026-12-23"],"weather_code":[3,61,71,0,2,95],"temperature_2m_max":[-1.5,2.5,0.4,-6.6,-3.0,1.0],"temperature_2m_min":[-7.4,-3.5,-5.0,-12.0,-9.0,-4.0],"sunrise":["2026-12-18T08:43","x","x","x","x","x"],"sunset":["2026-12-18T15:57","x","x","x","x","x"],"uv_index_max":[0.95,1,1,1,1,1],"precipitation_probability_max":[40,0,0,0,0,0]}}}}"#,
            times.join(","),
            temps.join(","),
            codes.join(","),
            days_flag.join(",")
        )
    }

    pub fn wttr_body() -> String {
        let slot = |t: i32, code: i32, temp: i32| format!(r#"{{"time":"{}","weatherCode":"{}","tempC":"{}"}}"#, t, code, temp);
        let day = |date: &str, mx: i32, mn: i32| {
            let hs: Vec<String> = (0..8).map(|i| slot(i * 300, if i == 4 { 113 } else { 116 }, mn + i)).collect();
            format!(r#"{{"date":"{}","maxtempC":"{}","mintempC":"{}","astronomy":[{{"sunrise":"08:43 AM","sunset":"03:57 PM"}}],"hourly":[{}]}}"#, date, mx, mn, hs.join(","))
        };
        format!(
            r#"{{"current_condition":[{{"temp_C":"-4","FeelsLikeC":"-9","humidity":"80","windspeedKmph":"11","pressure":"1010","uvIndex":"1","weatherCode":"113","localObsDateTime":"2026-12-18 09:15 PM"}}],
"weather":[{},{},{}]}}"#,
            day("2026-12-18", -1, -7),
            day("2026-12-19", 2, -3),
            day("2026-12-20", 0, -5)
        )
    }

    fn req(auto: bool) -> WxRequest {
        WxRequest { seq: 1, key: if auto { "auto".into() } else { "c:казань".into() }, auto, name: "Казань".into(), lat: Some(55.79), lon: Some(49.12) }
    }

    #[test]
    fn halves_round_to_the_even_number_like_in_the_old_island() {
        assert_eq!(round_i(2.5), 2);
        assert_eq!(round_i(3.5), 4);
        assert_eq!(round_i(-0.4), 0);
        assert_eq!(round_i(-3.5), -4);
        assert_eq!(round_i(-8.2), -8);
        assert_eq!(coord_text(55.7887), "55.7887");
        assert_eq!(coord_text(55.78871), "55.7887");
        assert_eq!(coord_text(49.0), "49");
        assert_eq!(coord_text(-0.00001), "0");
        assert_eq!(coord_text(-3.5), "-3.5");
        assert_eq!(url_encode("Казань"), "%D0%9A%D0%B0%D0%B7%D0%B0%D0%BD%D1%8C");
        assert_eq!(url_encode("a b-c.d"), "a%20b-c.d");
    }

    #[test]
    fn open_meteo_is_read_like_the_old_island_read_it() {
        let f = parse_open_meteo(&open_meteo_body(), "c:казань", "Казань", 55.79, 49.12).expect("forecast");
        assert_eq!((f.temp, f.feels, f.hum, f.wind), (-4, -8, 81, 12));
        // 1013.2 hPa = 760 mm
        assert_eq!(f.press, 760);
        assert_eq!(f.cond, "Пасмурно");
        assert_eq!(f.icon, WxIcon::Cloud);
        assert_eq!((f.hi, f.lo), (-2, -7));
        assert_eq!((f.sunrise.as_str(), f.sunset.as_str()), ("08:43", "15:57"));
        assert_eq!(f.rain_p, 40);
        assert!((f.uv - 0.95).abs() < 1e-9);
        assert_eq!(f.city, "Казань");
        // five days, the names are "Сегодня", "Завтра" and the weekday: 2026-12-20 is Sunday, 21 Monday, 22 Tuesday
        let names: Vec<&str> = f.days.iter().map(|d| d.d.as_str()).collect();
        assert_eq!(names, ["Сегодня", "Завтра", "Вс", "Пн", "Вт"]);
        assert_eq!(f.days[1].icon, WxIcon::Rain);
        assert_eq!(f.days[2].icon, WxIcon::Snow);
        assert_eq!(f.days[3].icon, WxIcon::Sun);
        assert_eq!((f.days[1].hi, f.days[1].lo), (2, -4));
        // eight hours: now, then 16:00, 18:00 ... 04:00 next day (every second hour)
        assert_eq!(f.hours.len(), 8);
        assert_eq!(f.hours[0].t, "Сейчас");
        assert_eq!(f.hours[1].t, "16:00");
        assert_eq!(f.hours[7].t, "04:00");
        assert_eq!(f.hours[0].v, 10);
        // 16:00 is rain, and it is not day any more
        assert_eq!(f.hours[1].icon, WxIcon::Rain);
        assert_eq!(f.hours[0].icon, WxIcon::Cloud);
    }

    #[test]
    fn a_short_day_list_or_broken_text_is_not_a_forecast() {
        // three days are not five
        let b = open_meteo_body().replace("\"2026-12-21\",\"2026-12-22\",\"2026-12-23\"", "");
        assert!(parse_open_meteo(&b, "k", "c", 1.0, 1.0).is_none());
        assert!(parse_open_meteo(&open_meteo_body(), "k", "c", 1.0, 1.0).is_some());
        assert!(parse_open_meteo("{}", "k", "c", 1.0, 1.0).is_none());
        assert!(parse_open_meteo("not json", "k", "c", 1.0, 1.0).is_none());
        assert!(parse_open_meteo(r#"{"current":{},"hourly":{},"daily":{}}"#, "k", "c", 1.0, 1.0).is_none());
    }

    #[test]
    fn wttr_is_the_second_source_with_three_days_and_hours_every_three() {
        let f = parse_wttr(&wttr_body(), "auto", "Казань", 55.79, 49.12).expect("forecast");
        assert_eq!((f.temp, f.feels, f.hum, f.wind, f.press), (-4, -9, 80, 11, 758));
        assert_eq!(f.rain_p, -1);
        assert_eq!(f.days.len(), 3);
        assert_eq!((f.hi, f.lo), (-1, -7));
        assert_eq!((f.sunrise.as_str(), f.sunset.as_str()), ("08:43", "15:57"));
        // 21:15 local: the clear sky is a moon
        assert_eq!(f.icon, WxIcon::Moon);
        assert_eq!(f.cond, "Ясно");
        // the first slot that is not older than 100 minutes: 18:00 on the 18th is 195 min ago, 21:00 (0.5 h ago) is the first
        assert_eq!(f.hours[0].t, "Сейчас");
        assert_eq!(f.hours.len(), 8);
        assert_eq!(f.hours[1].t, "00:00");
        assert_eq!(f.hours[2].t, "03:00");
        // the noon slot of a day gives its picture: 113 is sun
        assert_eq!(f.days[0].icon, WxIcon::Sun);
    }

    #[test]
    fn twelve_hour_clocks() {
        assert_eq!(clock_24("08:45 AM").as_deref(), Some("08:45"));
        assert_eq!(clock_24("12:05 PM").as_deref(), Some("12:05"));
        assert_eq!(clock_24("12:05 AM").as_deref(), Some("00:05"));
        assert_eq!(clock_24("7:30 PM").as_deref(), Some("19:30"));
        assert_eq!(clock_24("19:30"), None);
        assert!(obs_time("2026-12-18 09:15 PM").is_some());
        assert_eq!(obs_time("2026-12-18 09:15 PM").unwrap() % 1440, 21 * 60 + 15);
    }

    #[test]
    fn the_resolver_asks_open_meteo_then_wttr() {
        let mut r = Resolver::new();
        let mut net = Fake::default().on("api.open-meteo.com/v1/forecast?latitude=55.79&longitude=49.12&", Ok(&open_meteo_body()));
        let f = r.weather(&req(false), 0, &mut net).expect("forecast");
        assert_eq!(f.temp, -4);
        assert_eq!(net.asked.len(), 1);
        // open-meteo is down: wttr.in answers
        let mut net = Fake::default().on("api.open-meteo.com", Err("HTTP 500")).on("wttr.in/55.79,49.12?format=j1", Ok(&wttr_body()));
        let f = r.weather(&req(false), 0, &mut net).expect("forecast");
        assert_eq!(f.rain_p, -1);
        assert!(net.logs.iter().any(|l| l.contains("open-meteo failed")));
        // nobody answers
        let mut net = Fake::default();
        assert!(r.weather(&req(false), 0, &mut net).is_none());
        // a garbled answer is the same as no answer
        let mut net = Fake::default().on("api.open-meteo.com", Ok("<html>")).on("wttr.in", Ok("<html>"));
        assert!(r.weather(&req(false), 0, &mut net).is_none());
    }

    #[test]
    fn the_place_of_the_person_comes_from_the_ip_and_is_kept_for_half_an_hour() {
        let mut r = Resolver::new();
        let ip = r#"{"latitude":55.7887,"longitude":49.1221,"city":"Казань"}"#;
        let mut net = Fake::default().on("ipwho.is", Ok(ip)).on("api.open-meteo.com", Ok(&open_meteo_body()));
        let f = r.weather(&req(true), 1_000, &mut net).expect("forecast");
        assert_eq!(f.city, "Казань");
        assert_eq!(f.key, "auto");
        assert!(net.asked.iter().any(|a| a.contains("latitude=55.7887&longitude=49.1221")));
        // within 30 minutes the IP is not asked again
        let mut net = Fake::default().on("api.open-meteo.com", Ok(&open_meteo_body()));
        r.weather(&req(true), 1_000 + 29 * 60_000, &mut net).expect("forecast");
        assert!(!net.asked.iter().any(|a| a.starts_with("ip")));
        // later it is: the first service is down, the second one answers
        let mut net = Fake::default().on("ipwho.is", Err("HTTP 429")).on("ipapi.co/json/", Ok(r#"{"latitude":59.93,"longitude":30.31,"city":"Санкт-Петербург"}"#)).on("api.open-meteo.com", Ok(&open_meteo_body()));
        let f = r.weather(&req(true), 1_000 + 31 * 60_000, &mut net).expect("forecast");
        assert_eq!(f.city, "Санкт-Петербург");
        // both are down: the old place is used; with no old place there is no weather
        let mut net = Fake::default().on("api.open-meteo.com", Ok(&open_meteo_body()));
        let f = r.weather(&req(true), 1_000 + 90 * 60_000, &mut net).expect("forecast");
        assert_eq!(f.city, "Санкт-Петербург");
        let mut fresh = Resolver::new();
        assert!(fresh.weather(&req(true), 0, &mut Fake::default()).is_none());
        // "0, 0" is not a place
        let mut net = Fake::default().on("ipwho.is", Ok(r#"{"latitude":0,"longitude":0,"city":""}"#));
        assert!(fresh.weather(&req(true), 0, &mut net).is_none());
    }

    #[test]
    fn a_saved_city_without_a_place_is_looked_up_by_its_name() {
        let mut r = Resolver::new();
        let geo = r#"{"results":[{"name":"Казань","admin1":"Татарстан","country":"Россия","latitude":55.78874,"longitude":49.12214}]}"#;
        let mut net = Fake::default().on("geocoding-api.open-meteo.com", Ok(geo)).on("api.open-meteo.com", Ok(&open_meteo_body()));
        let mut rq = req(false);
        rq.lat = None;
        rq.lon = None;
        let f = r.weather(&rq, 0, &mut net).expect("forecast");
        assert!((f.lat - 55.78874).abs() < 1e-9);
        assert!(net.asked.iter().any(|a| a.contains("latitude=55.7887&longitude=49.1221")));
        // nothing is found: no weather
        let mut net = Fake::default().on("geocoding-api.open-meteo.com", Ok(r#"{}"#)).on("nominatim", Ok("[]"));
        assert!(r.weather(&rq, 0, &mut net).is_none());
    }

    #[test]
    fn the_search_of_a_city() {
        let geo = r#"{"results":[{"name":"Казань","admin1":"Татарстан","country":"Россия","latitude":55.78874,"longitude":49.12214},{"name":"Казань","country":"Россия","latitude":1.0,"longitude":2.0},{"name":"","latitude":1,"longitude":1}]}"#;
        let mut net = Fake::default().on("geocoding-api.open-meteo.com/v1/search?name=%D0%9A%D0%B0%D0%B7%D0%B0%D0%BD%D1%8C&count=6&language=ru&format=json", Ok(geo));
        let r = search_city("Казань", &mut net).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].sub, "Татарстан, Россия");
        assert_eq!(r[1].sub, "Россия");
        // open-meteo knows nothing: OpenStreetMap does
        let osm = r#"[{"name":"Tokyo","display_name":"Tokyo, Japan","lat":"35.68","lon":"139.69","address":{"state":"Tokyo","country":"Japan"}},{"display_name":"Токио, Япония","lat":"35.7","lon":"139.7","address":{}}]"#;
        let mut net = Fake::default().on("geocoding-api", Ok(r#"{"generationtime_ms":0.5}"#)).on("nominatim.openstreetmap.org/search?q=Tokyo&", Ok(osm));
        let r = search_city("Tokyo", &mut net).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].name, "Tokyo");
        assert_eq!(r[0].sub, "Tokyo, Japan");
        assert_eq!(r[1].name, "Токио");
        assert_eq!(r[1].sub, "");
        assert!((r[0].lon - 139.69).abs() < 1e-9);
        // the first source is down, the second one finds nothing: that is "nothing found", not an error
        let mut net = Fake::default().on("geocoding-api", Err("timeout")).on("nominatim", Ok("[]"));
        assert_eq!(search_city("zzzz", &mut net).unwrap().len(), 0);
        // both are down
        let mut net = Fake::default();
        assert!(search_city("zzzz", &mut net).is_err());
        // the first is down and the second is garbage
        let mut net = Fake::default().on("geocoding-api", Err("x")).on("nominatim", Ok("<html>"));
        assert!(search_city("zzzz", &mut net).is_err());
    }

    #[test]
    fn words_and_pictures() {
        assert_eq!(wmo_icon(0, true), WxIcon::Sun);
        assert_eq!(wmo_icon(1, false), WxIcon::Moon);
        assert_eq!(wmo_icon(2, false), WxIcon::PCloud);
        assert_eq!(wmo_icon(48, true), WxIcon::Fog);
        assert_eq!(wmo_icon(55, true), WxIcon::Drizzle);
        assert_eq!(wmo_icon(82, true), WxIcon::Rain);
        assert_eq!(wmo_icon(86, true), WxIcon::Snow);
        assert_eq!(wmo_icon(99, true), WxIcon::Storm);
        assert_eq!(wmo_icon(4, true), WxIcon::Cloud);
        assert_eq!(wmo_text(81), "Ливень");
        assert_eq!(wmo_text(85), "Снегопад");
        assert_eq!(wmo_text(66), "Дождь");
        assert_eq!(wmo_text(10), "Облачно");
        assert_eq!(wwo_icon(176), WxIcon::Rain);
        assert_eq!(wwo_icon(335), WxIcon::Snow);
        assert_eq!(wwo_icon(266), WxIcon::Drizzle);
        assert_eq!(wwo_icon(389), WxIcon::Storm);
        assert_eq!(uv_text(0.4), "0 · низкий");
        assert_eq!(uv_text(3.0), "3 · умеренный");
        assert_eq!(uv_text(6.4), "6 · высокий");
        assert_eq!(uv_text(8.0), "8 · очень высокий");
        // every picture is readable path data
        for i in WxIcon::ALL {
            assert!(crate::svgpath::parse(i.path()).is_some(), "{:?}", i);
        }
    }
}
