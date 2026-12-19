//! The sampler of the "Система" tab: processor, memory, graphics card, network, temperatures.
//!
//! It runs on its own thread and only while the tab is open (`ON`), so it costs nothing the rest of the time. Once a second it
//! sends a `SysSample` to the window. Everything is read like the PowerShell island did, but without WMI and PowerShell:
//! - the processor: `GetSystemTimes` (the difference between two readings),
//! - the memory: `GlobalMemoryStatusEx`,
//! - the graphics card: the performance counters "GPU Engine" and "GPU Adapter Memory" (what the Task Manager shows),
//! - the network: the byte counters of the adapters that are up,
//! - the temperatures: the counter "Thermal Zone Information" and, for NVIDIA, `nvidia-smi`.
//! What the machine does not have is reported as "not known" (a negative number) and the tab says so.

use super::{log, MediaMsg};
use dynamic_island::sysview::SysSample;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetIfEntry2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA};
use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD, REG_QWORD, REG_SZ};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetSystemTimes;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

/// The interface sets this while the tab "Система" is open.
pub static ON: AtomicBool = AtomicBool::new(false);

const GIB: f64 = 1_073_741_824.0;

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------------------------- registry

unsafe fn reg_open(root: HKEY, path: &str) -> Option<HKEY> {
    let mut k: HKEY = null_mut();
    if RegOpenKeyExW(root, wz(path).as_ptr(), 0, KEY_READ, &mut k) == 0 {
        Some(k)
    } else {
        None
    }
}

/// The type and the bytes of a value.
unsafe fn reg_value(k: HKEY, name: &str) -> Option<(u32, Vec<u8>)> {
    let n = wz(name);
    let mut ty: u32 = 0;
    let mut size: u32 = 0;
    if RegQueryValueExW(k, n.as_ptr(), null(), &mut ty, null_mut(), &mut size) != 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 2];
    let mut got = size;
    if RegQueryValueExW(k, n.as_ptr(), null(), &mut ty, buf.as_mut_ptr(), &mut got) != 0 {
        return None;
    }
    buf.truncate(got as usize);
    Some((ty, buf))
}

fn reg_text(v: &(u32, Vec<u8>)) -> Option<String> {
    if v.0 != REG_SZ {
        return None;
    }
    let u: Vec<u16> = v.1.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&u).trim().to_string())
}

/// A number from a value that may be a QWORD, a DWORD or 8 plain bytes (the video memory is stored in different ways).
fn reg_u64(v: &(u32, Vec<u8>)) -> Option<u64> {
    let b = &v.1;
    match v.0 {
        t if t == REG_QWORD || t == REG_BINARY || t == REG_DWORD => {
            if b.is_empty() {
                return None;
            }
            let mut a = [0u8; 8];
            let n = b.len().min(8);
            a[..n].copy_from_slice(&b[..n]);
            Some(u64::from_le_bytes(a))
        }
        _ => None,
    }
}

/// The name of the processor.
fn cpu_name() -> String {
    unsafe {
        let Some(k) = reg_open(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") else { return String::new() };
        let r = reg_value(k, "ProcessorNameString").and_then(|v| reg_text(&v)).unwrap_or_default();
        RegCloseKey(k);
        r
    }
}

/// The name and the video memory (GB) of the graphics card: of the display adapters of the system the one with the most memory
/// (the virtual ones do not count).
fn gpu_info() -> (String, f32) {
    unsafe {
        let Some(k) = reg_open(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11cd-be10-08002be10318}") else { return (String::new(), 0.0) };
        let (mut best, mut name, mut vram) = (-1.0f64, String::new(), 0.0f64);
        let mut i = 0u32;
        while i < 200 {
            let mut buf = [0u16; 256];
            let mut len = 256u32;
            let r = RegEnumKeyExW(k, i, buf.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut());
            i += 1;
            if r == 259 {
                break; // ERROR_NO_MORE_ITEMS
            }
            if r != 0 {
                continue;
            }
            let sub = String::from_utf16_lossy(&buf[..len as usize]);
            if sub.len() != 4 || !sub.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Some(sk) = reg_open(k, &sub) else { continue };
            let desc = reg_value(sk, "DriverDesc").and_then(|v| reg_text(&v));
            let mem = reg_value(sk, "HardwareInformation.qwMemorySize").or_else(|| reg_value(sk, "HardwareInformation.MemorySize")).and_then(|v| reg_u64(&v)).unwrap_or(0) as f64;
            RegCloseKey(sk);
            let Some(desc) = desc else { continue };
            let low = desc.to_lowercase();
            let score = if low.contains("microsoft basic") || low.contains("remote display") || low.contains("virtual") { -2.0 } else { mem };
            if score > best {
                best = score;
                name = desc;
                vram = mem;
            }
        }
        RegCloseKey(k);
        (name, (vram / GIB) as f32)
    }
}

// ---------------------------------------------------------------------------------------------- performance counters

/// One performance counter (it may have many instances: a wildcard in the path). Read with `values`.
struct Counter {
    query: isize,
    counter: isize,
}

impl Counter {
    fn new(path: &str) -> Result<Counter, u32> {
        unsafe {
            let mut query: isize = 0;
            let r = PdhOpenQueryW(null(), 0, &mut query);
            if r != 0 {
                return Err(r);
            }
            let mut counter: isize = 0;
            let r = PdhAddEnglishCounterW(query, wz(path).as_ptr(), 0, &mut counter);
            if r != 0 {
                PdhCloseQuery(query);
                return Err(r);
            }
            // the first reading is only a starting point: rates need two
            PdhCollectQueryData(query);
            Ok(Counter { query, counter })
        }
    }

    fn collect(&self) {
        unsafe {
            PdhCollectQueryData(self.query);
        }
    }

    /// (instance, value) of every instance; `None` when the counter cannot be read.
    fn values(&self) -> Option<Vec<(String, f64)>> {
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            let r = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut());
            if r != PDH_MORE_DATA {
                return if r == 0 { Some(Vec::new()) } else { None };
            }
            // 8-byte units: the items hold pointers and doubles
            let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            let r = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, items);
            if r != 0 {
                return None;
            }
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count as usize {
                let it = &*items.add(i);
                // 0 = valid, 1 = new data
                if it.FmtValue.CStatus > 1 || it.szName.is_null() {
                    continue;
                }
                let mut n = 0usize;
                while *it.szName.add(n) != 0 && n < 512 {
                    n += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, n));
                out.push((name, it.FmtValue.Anonymous.doubleValue));
            }
            Some(out)
        }
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// The name of an engine without the process in front of it ("pid_1234_luid_..._eng_0_engtype_3D" -> "luid_..._eng_0_engtype_3D"):
/// the Task Manager adds up all processes that use the same engine.
fn engine_of(name: &str) -> &str {
    match name.strip_prefix("pid_") {
        Some(rest) => match rest.find('_') {
            Some(i) if rest[..i].chars().all(|c| c.is_ascii_digit()) => &rest[i + 1..],
            _ => name,
        },
        None => name,
    }
}

// ---------------------------------------------------------------------------------------------- meters

/// The load of the processor since the previous reading.
struct CpuMeter {
    prev: Option<(u64, u64, u64)>,
}

impl CpuMeter {
    fn read(&mut self) -> f32 {
        unsafe {
            let (mut i, mut k, mut u): (FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
            if GetSystemTimes(&mut i, &mut k, &mut u) == 0 {
                return -1.0;
            }
            let q = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
            let cur = (q(i), q(k), q(u));
            let r = match self.prev {
                Some(p) => {
                    let (di, dk, du) = (cur.0.wrapping_sub(p.0), cur.1.wrapping_sub(p.1), cur.2.wrapping_sub(p.2));
                    // the kernel time includes the idle time
                    let tot = dk + du;
                    if tot > 0 {
                        (100.0 * tot.saturating_sub(di) as f64 / tot as f64).clamp(0.0, 100.0) as f32
                    } else {
                        -1.0
                    }
                }
                None => -1.0,
            };
            self.prev = Some(cur);
            r
        }
    }
}

/// (load %, used GB, total GB)
fn memory() -> Option<(f32, f32, f32)> {
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return None;
        }
        Some((m.dwMemoryLoad as f32, ((m.ullTotalPhys - m.ullAvailPhys) as f64 / GIB) as f32, (m.ullTotalPhys as f64 / GIB) as f32))
    }
}

/// Bytes received and sent by all adapters that are up (not the loopback and not the tunnels).
fn net_totals() -> Option<(u64, u64)> {
    unsafe {
        let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u64> = Vec::new();
        let mut ok = false;
        for _ in 0..4 {
            buf = vec![0u64; (size as usize).div_ceil(8) + 1];
            let r = GetAdaptersAddresses(0, flags, null(), buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut size);
            if r == 0 {
                ok = true;
                break;
            }
            if r != 111 {
                break; // anything but ERROR_BUFFER_OVERFLOW
            }
        }
        if !ok {
            return None;
        }
        let (mut rx, mut tx) = (0u64, 0u64);
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            // 1 = up; 24 = loopback, 131 = tunnel
            if a.OperStatus == 1 && a.IfType != 24 && a.IfType != 131 {
                let mut idx = a.Anonymous1.Anonymous.IfIndex;
                if idx == 0 {
                    idx = a.Ipv6IfIndex;
                }
                let mut row: MIB_IF_ROW2 = std::mem::zeroed();
                row.InterfaceIndex = idx;
                if GetIfEntry2(&mut row) == 0 {
                    rx += row.InOctets;
                    tx += row.OutOctets;
                }
            }
            p = a.Next;
        }
        Some((rx, tx))
    }
}

/// The speed of the network between two readings.
struct NetMeter {
    prev: Option<(Instant, u64, u64)>,
}

impl NetMeter {
    /// (down, up) in bytes per second; the first reading only starts the measuring (0, 0); (-1, -1) when it cannot be read.
    fn read(&mut self) -> (f32, f32) {
        let Some((rx, tx)) = net_totals() else { return (-1.0, -1.0) };
        let now = Instant::now();
        let mut r = (0.0, 0.0);
        if let Some((t, prx, ptx)) = self.prev {
            let dt = (now - t).as_secs_f64();
            if dt > 0.05 {
                r = ((rx.saturating_sub(prx) as f64 / dt) as f32, (tx.saturating_sub(ptx) as f64 / dt) as f32);
            }
        }
        self.prev = Some((now, rx, tx));
        r
    }
}

/// Where nvidia-smi is (the temperature of an NVIDIA card).
fn find_nvsmi() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&p) {
            let c = d.join("nvidia-smi.exe");
            if c.is_file() {
                return Some(c);
            }
        }
    }
    let mut list = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        list.push(PathBuf::from(pf).join("NVIDIA Corporation").join("NVSMI").join("nvidia-smi.exe"));
    }
    if let Some(sr) = std::env::var_os("SystemRoot") {
        list.push(PathBuf::from(sr).join("System32").join("nvidia-smi.exe"));
    }
    list.into_iter().find(|c| c.is_file())
}

fn nvsmi_temp(path: &Path) -> Option<f32> {
    let mut cmd = std::process::Command::new(path);
    cmd.args(["--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next()?.trim().parse::<f32>().ok()
}

// ---------------------------------------------------------------------------------------------- the thread

/// What does not change: read once, when the tab is opened for the first time.
struct Info {
    cpu_name: String,
    threads: u32,
    gpu_name: String,
    vram_total: f32,
    nvsmi: Option<PathBuf>,
}

impl Info {
    fn read() -> Info {
        let (gpu_name, vram_total) = gpu_info();
        Info {
            cpu_name: cpu_name(),
            threads: std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1),
            gpu_name,
            vram_total,
            nvsmi: find_nvsmi(),
        }
    }
}

/// The meters that run while the tab is open.
struct Run {
    cpu: CpuMeter,
    net: NetMeter,
    gpu_engine: Option<Counter>,
    gpu_memory: Option<Counter>,
    thermal: Option<Counter>,
    temps_at: Option<Instant>,
    cpu_temp: f32,
    gpu_temp: f32,
}

impl Run {
    /// The processor and the network work with differences: take a first reading, wait a moment, then report.
    fn start(info: &Info) -> Run {
        let open = |path: &str, what: &str| match Counter::new(path) {
            Ok(c) => Some(c),
            Err(e) => {
                log(&format!("sys: {} counters are not available (0x{:08X})", what, e));
                None
            }
        };
        let mut run = Run {
            cpu: CpuMeter { prev: None },
            net: NetMeter { prev: None },
            gpu_engine: open(r"\GPU Engine(*)\Utilization Percentage", "gpu"),
            gpu_memory: open(r"\GPU Adapter Memory(*)\Dedicated Usage", "gpu memory"),
            thermal: open(r"\Thermal Zone Information(*)\Temperature", "temperature"),
            temps_at: None,
            cpu_temp: -1.0,
            gpu_temp: -1.0,
        };
        run.cpu.read();
        run.net.read();
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            log(&format!(
                "sys: cpu '{}' ({} threads), gpu '{}' ({:.1} GB), counters: gpu {}, temperature {}, nvidia-smi {}",
                info.cpu_name,
                info.threads,
                info.gpu_name,
                info.vram_total,
                if run.gpu_engine.is_some() { "yes" } else { "no" },
                if run.thermal.is_some() { "yes" } else { "no" },
                if info.nvsmi.is_some() { "yes" } else { "no" }
            ));
        }
        std::thread::sleep(Duration::from_millis(350));
        run
    }

    /// The load of the busiest engine of the graphics card (like the Task Manager), -1 = not known.
    fn gpu_load(&self) -> f32 {
        let Some(c) = &self.gpu_engine else { return -1.0 };
        c.collect();
        let Some(vals) = c.values() else { return -1.0 };
        let mut by: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
        for (n, v) in &vals {
            *by.entry(engine_of(n)).or_insert(0.0) += v.max(0.0);
        }
        by.values().fold(0.0f64, |a, b| a.max(*b)).min(100.0) as f32
    }

    /// The video memory in use (GB) of the busiest adapter, -1 = not known.
    fn vram(&self) -> f32 {
        let Some(c) = &self.gpu_memory else { return -1.0 };
        c.collect();
        let Some(vals) = c.values() else { return -1.0 };
        (vals.iter().fold(0.0f64, |a, (_, v)| a.max(*v)) / GIB) as f32
    }

    /// The temperatures change slowly: asked every 4 seconds.
    fn temps(&mut self, info: &Info) {
        if matches!(self.temps_at, Some(t) if t.elapsed() < Duration::from_secs(4)) {
            return;
        }
        self.temps_at = Some(Instant::now());
        self.cpu_temp = -1.0;
        if let Some(c) = &self.thermal {
            c.collect();
            if let Some(vals) = c.values() {
                // Kelvin; the hottest zone that makes sense
                let mx = vals.iter().map(|(_, v)| v - 273.15).filter(|c| *c > 0.0 && *c < 130.0).fold(-1.0f64, f64::max);
                self.cpu_temp = mx as f32;
            }
        }
        self.gpu_temp = info.nvsmi.as_deref().and_then(nvsmi_temp).unwrap_or(-1.0);
    }

    fn sample(&mut self, info: &Info) -> SysSample {
        let cpu = self.cpu.read();
        let mem = memory();
        let gpu = self.gpu_load();
        let vram = if gpu >= 0.0 { self.vram() } else { -1.0 };
        let (down, up) = self.net.read();
        self.temps(info);
        SysSample {
            cpu,
            cpu_name: info.cpu_name.clone(),
            threads: info.threads,
            cpu_temp: self.cpu_temp,
            gpu,
            gpu_name: info.gpu_name.clone(),
            vram,
            vram_total: info.vram_total,
            gpu_temp: self.gpu_temp,
            ram: mem.map(|m| m.0).unwrap_or(-1.0),
            ram_used: mem.map(|m| m.1).unwrap_or(0.0),
            ram_total: mem.map(|m| m.2).unwrap_or(0.0),
            net_down: down,
            net_up: up,
        }
    }
}

/// The thread: waits until the tab is open, then reads the system once a second and posts the result to the window.
pub fn spawn(hwnd: isize, msg: u32, tx: Sender<MediaMsg>) {
    let _ = std::thread::Builder::new().name("system".into()).spawn(move || {
        let mut info: Option<Info> = None;
        let mut run: Option<Run> = None;
        loop {
            if !ON.load(Ordering::Acquire) {
                // the tab is closed: nothing is open, nothing is read
                run = None;
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            let t0 = Instant::now();
            let inf: &Info = info.get_or_insert_with(Info::read);
            let r = run.get_or_insert_with(|| Run::start(inf));
            let s = r.sample(inf);
            if tx.send(MediaMsg::Sys(s)).is_err() {
                break;
            }
            unsafe {
                PostMessageW(hwnd as _, msg, 0, 0);
            }
            let left = 1000u64.saturating_sub(t0.elapsed().as_millis() as u64);
            std::thread::sleep(Duration::from_millis(left.max(30)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_are_added_up_over_the_processes() {
        assert_eq!(engine_of("pid_1234_luid_0x00000000_0x0000E0A3_phys_0_eng_0_engtype_3D"), "luid_0x00000000_0x0000E0A3_phys_0_eng_0_engtype_3D");
        assert_eq!(engine_of("pid_9_luid_x_eng_1"), "luid_x_eng_1");
        assert_eq!(engine_of("luid_x_eng_1"), "luid_x_eng_1");
        assert_eq!(engine_of("pid_abc_luid"), "pid_abc_luid");
    }

    #[test]
    fn numbers_from_the_registry() {
        assert_eq!(reg_u64(&(REG_QWORD, 8_589_934_592u64.to_le_bytes().to_vec())), Some(8_589_934_592));
        assert_eq!(reg_u64(&(REG_DWORD, 1024u32.to_le_bytes().to_vec())), Some(1024));
        assert_eq!(reg_u64(&(REG_SZ, vec![1, 0])), None);
        let text: Vec<u8> = "GPU\0".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(reg_text(&(REG_SZ, text)), Some("GPU".to_string()));
    }
}
