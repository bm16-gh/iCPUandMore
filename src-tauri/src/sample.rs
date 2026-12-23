//! Reads CPU, memory, GPU and frozen windows. One `read` gives everything the widget shows.

use crate::list::Lister;
use crate::model::{Proc, ProcId, Raw, Reading, Totals};
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA,
    PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::Threading::{GetActiveProcessorCount, GetSystemTimes};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible};

/// Every processor group, for `GetActiveProcessorCount`.
const ALL_GROUPS: u16 = 0xFFFF;
/// GPU use below this counts as none.
const LEAST_GPU: f64 = 0.05;
/// GPU use is an average since the last look, and a shorter gap than this gives wild figures.
const FIRST_GAP: Duration = Duration::from_millis(500);

/// Takes readings, and remembers the last one, because CPU use is the change between two.
pub struct Sampler {
    lister: Lister,
    processors: u32,
    last: Option<Last>,
    times: Option<Times>,
    /// The last full reading's processes, and their CPU use that belongs to none of them.
    procs: Arc<Vec<Proc>>,
    other_cpu: f32,
    gpu_total: Option<f32>,
    gpu: Gpu,
}

struct Last {
    at: Instant,
    times: Option<Times>,
    cpu_times: HashMap<ProcId, u64>,
}

enum Gpu {
    /// The counters are still opening on their own thread.
    Opening(Receiver<Counters>),
    Ready(Counters),
    /// This PC has no GPU counters, or they wouldn't open.
    Missing,
}

impl Sampler {
    /// Returns at once. GPU figures are None until their counters are open, about half a second later.
    pub fn new() -> Self {
        let (send, receive) = channel();
        // If the thread can't start or the counters don't open, `send` is dropped and `receive` says so.
        let _ = std::thread::Builder::new().name("gpu setup".into()).spawn(move || {
            if let Some(c) = Counters::open() {
                // If the sampler is already gone, `c` comes back in the error and closes itself.
                let _ = send.send(c);
            }
        });
        // SAFETY: takes a plain number and touches no memory of ours.
        let processors = unsafe { GetActiveProcessorCount(ALL_GROUPS) }.max(1);
        Self { lister: Lister::new(), processors, last: None, times: None, procs: Arc::default(), other_cpu: 0.0, gpu_total: None, gpu: Gpu::Opening(receive) }
    }

    /// Refreshes CPU, memory and frozen windows, which costs little. The processes and the GPU stay as they were in the last
    /// full `read`, because those two are nearly all of the work.
    pub fn glance(&mut self) -> Reading {
        let times = times();
        let mut totals = memory();
        if let (Some(before), Some(now)) = (self.times, times) {
            totals.cpu = total_cpu(before, now) as f32;
        }
        self.times = times;
        totals.other_cpu = self.other_cpu;
        // The counters open a moment after the app does, so the first full reading had none.
        if self.gpu_total.is_none() {
            self.gpu_total = self.gpu.read().total;
        }
        totals.gpu = self.gpu_total;
        Reading { procs: self.procs.clone(), totals, frozen: frozen() }
    }

    /// CPU figures are averages since the last call, and 0 in the first.
    pub fn read(&mut self) -> Reading {
        let (at, times) = (Instant::now(), times());
        let all = self.lister.list();
        let gpu = self.gpu.read();

        let (mut cpus, mut total) = (vec![0.0; all.len()], 0.0);
        if let Some(last) = &self.last {
            let wall = at.duration_since(last.at);
            cpus = all.iter().map(|p| cpu(p, &last.cpu_times, wall, self.processors)).collect();
            if let (Some(before), Some(now)) = (last.times, times) {
                total = total_cpu(before, now);
            }
        }
        // An empty list means Windows refused. Keeping it would make every process look new next time.
        if !all.is_empty() {
            self.last = Some(Last { at, times, cpu_times: all.iter().map(|p| (p.id, p.cpu_time)).collect() });
        }

        let mut totals = memory();
        self.other_cpu = (total - cpus.iter().sum::<f64>()).max(0.0) as f32;
        totals.other_cpu = self.other_cpu;
        // The headline figure covers the time since it was last shown, which may be shorter than the processes' figures do.
        if let (Some(before), Some(now)) = (self.times, times) {
            totals.cpu = total_cpu(before, now) as f32;
        }
        self.times = times;
        self.gpu_total = gpu.total;
        totals.gpu = gpu.total;
        let procs: Vec<Proc> = all
            .into_iter()
            .zip(cpus)
            .map(|(raw, cpu)| {
                let pid = raw.id.pid;
                Proc { raw, cpu: cpu as f32, gpu: gpu.use_by_pid.get(&pid).copied() }
            })
            .collect();
        self.procs = Arc::new(procs);
        Reading { procs: self.procs.clone(), totals, frozen: frozen() }
    }
}

/// Share of the whole PC, 0 to 100. A process that wasn't there last time counts all its CPU time.
fn cpu(p: &Raw, before: &HashMap<ProcId, u64>, wall: Duration, processors: u32) -> f64 {
    let used = p.cpu_time.saturating_sub(before.get(&p.id).copied().unwrap_or(0));
    let possible = wall.as_secs_f64() * 1e7 * f64::from(processors);
    if possible > 0.0 {
        (used as f64 / possible * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Time all processors have spent since the PC started, in 100 ns steps.
#[derive(Clone, Copy)]
struct Times {
    idle: u64,
    /// Idle time included.
    all: u64,
}

fn times() -> Option<Times> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: Windows writes one FILETIME to each.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Windows counts idle time as kernel time.
    (ok != 0).then(|| Times { idle: n(idle), all: n(kernel) + n(user) })
}

fn total_cpu(before: Times, now: Times) -> f64 {
    let (idle, all) = (now.idle.saturating_sub(before.idle), now.all.saturating_sub(before.all));
    if all == 0 {
        return 0.0;
    }
    (100.0 - idle as f64 / all as f64 * 100.0).clamp(0.0, 100.0)
}

/// Totals with only the memory figures filled in. All 0 if Windows refuses.
fn memory() -> Totals {
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut i = PERFORMANCE_INFORMATION { cb: size, ..Default::default() };
    // SAFETY: `i` is as long as stated.
    if unsafe { GetPerformanceInfo(&mut i, size) } == 0 {
        return Totals::default();
    }
    let bytes = |pages: usize| pages as u64 * i.PageSize as u64;
    Totals {
        memory: bytes(i.PhysicalTotal.saturating_sub(i.PhysicalAvailable)),
        memory_all: bytes(i.PhysicalTotal),
        committed: bytes(i.CommitTotal),
        commit_limit: bytes(i.CommitLimit),
        ..Default::default()
    }
}

/// GPU figures from one look. Empty when there are none.
#[derive(Debug, Default, PartialEq)]
struct GpuReading {
    use_by_pid: HashMap<u32, f32>,
    total: Option<f32>,
}

impl Gpu {
    fn read(&mut self) -> GpuReading {
        if let Gpu::Opening(receive) = self {
            match receive.try_recv() {
                Ok(c) => *self = Gpu::Ready(c),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => *self = Gpu::Missing,
            }
        }
        match self {
            Gpu::Ready(c) if c.opened.elapsed() >= FIRST_GAP => c.read(),
            _ => GpuReading::default(),
        }
    }
}

/// An open PDH query. Closes itself when dropped.
struct Counters {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    opened: Instant,
    room: Vec<u64>,
}

// SAFETY: PDH handles aren't tied to the thread that opened them, and only one thread has them at a time.
unsafe impl Send for Counters {}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: `query` is open and nothing uses it after this. Its counters close with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counters {
    /// Takes about half a second.
    fn open() -> Option<Self> {
        let mut query = null_mut();
        // SAFETY: no log file, and `query` receives the handle.
        if unsafe { PdhOpenQueryW(null(), 0, &mut query) } != 0 {
            return None;
        }
        // Made before the counters are added, so the query closes if that fails.
        let mut c = Self { query, engines: null_mut(), opened: Instant::now(), room: vec![] };
        c.engines = c.add(r"\GPU Engine(*)\Utilization Percentage")?;
        // The first look only sets the starting point. If it fails, the next one does that instead.
        // SAFETY: `query` is open.
        unsafe { PdhCollectQueryData(c.query) };
        c.opened = Instant::now();
        Some(c)
    }

    fn add(&self, path: &str) -> Option<PDH_HCOUNTER> {
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut counter = null_mut();
        // SAFETY: `query` is open, `path` ends in a zero and `counter` receives the handle.
        let s = unsafe { PdhAddEnglishCounterW(self.query, path.as_ptr(), 0, &mut counter) };
        (s == 0).then_some(counter)
    }

    fn read(&mut self) -> GpuReading {
        // SAFETY: `query` is open.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return GpuReading::default();
        }
        let (use_by_pid, total) = engine_use(&self.values(self.engines));
        GpuReading { use_by_pid, total }
    }

    /// The name and value of each instance, without those that have no value this time.
    fn values(&mut self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        // The list can grow between asking its size and fetching it, so try a few times.
        for _ in 0..5 {
            let (mut bytes, mut count) = (0, 0);
            // SAFETY: with a size of 0 Windows only writes the size it needs.
            let s = unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, null_mut()) };
            if s != PDH_MORE_DATA {
                return vec![];
            }
            let need = bytes as usize / 8 + 512;
            if self.room.len() < need {
                self.room.resize(need, 0);
            }
            bytes = (self.room.len() * 8) as u32;
            let items = self.room.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: `room` is `bytes` long and aligned for these items.
            match unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, items) } {
                0 => {
                    // SAFETY: Windows wrote `count` items at the start of `room`.
                    let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
                    return items.iter().filter_map(value).collect();
                }
                PDH_MORE_DATA => {}
                _ => return vec![],
            }
        }
        vec![]
    }
}

fn value(i: &PDH_FMT_COUNTERVALUE_ITEM_W) -> Option<(String, f64)> {
    if !matches!(i.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) || i.szName.is_null() {
        return None;
    }
    // SAFETY: the values were asked for as doubles, and this one is marked valid.
    let v = unsafe { i.FmtValue.Anonymous.doubleValue };
    // SAFETY: the name lies in the same buffer as the item and ends in a zero.
    let name = unsafe {
        let end = (0..).take_while(|n| *i.szName.add(*n) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(i.szName, end))
    };
    v.is_finite().then_some((name, v.max(0.0)))
}

/// One engine of one graphics card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Engine {
    luid: (u32, u32),
    /// Which card, when several are linked and share a LUID.
    card: u32,
    number: u32,
}

/// Reads a name such as "pid_1234_luid_0x00000000_0x0000D1B2_phys_0_eng_3_engtype_3D".
fn engine(name: &str) -> Option<(u32, Engine)> {
    let mut parts = name.split('_');
    let mut after = |label: &str| if parts.next()? == label { parts.next() } else { None };
    let pid = after("pid")?.parse().ok()?;
    let high = hex(after("luid")?)?;
    let low = hex(parts.next()?)?;
    let mut after = |label: &str| if parts.next()? == label { parts.next()?.split('#').next()?.parse().ok() } else { None };
    Some((pid, Engine { luid: (high, low), card: after("phys")?, number: after("eng")? }))
}

fn hex(s: &str) -> Option<u32> {
    u32::from_str_radix(s.strip_prefix("0x")?, 16).ok()
}

/// Each process's busiest engine, and the busiest engine across all processes.
/// The total is None when no engine is listed.
fn engine_use(values: &[(String, f64)]) -> (HashMap<u32, f32>, Option<f32>) {
    let (mut by_process, mut by_engine) = (HashMap::<_, f64>::new(), HashMap::<_, f64>::new());
    for (name, v) in values {
        if let Some((pid, e)) = engine(name) {
            *by_process.entry((pid, e)).or_default() += *v;
            *by_engine.entry(e).or_default() += *v;
        }
    }
    let mut busiest = HashMap::<u32, f32>::new();
    for ((pid, _), v) in by_process {
        if v >= LEAST_GPU {
            let b = busiest.entry(pid).or_default();
            *b = b.max(v.min(100.0) as f32);
        }
    }
    (busiest, by_engine.into_values().reduce(f64::max).map(|v| v.min(100.0) as f32))
}

/// PIDs with a visible window that has stopped responding. Only asks Windows, never the windows themselves.
fn frozen() -> Vec<u32> {
    let mut pids: Vec<u32> = vec![];
    // SAFETY: `look` gets a pointer to `pids`, which outlives the call and isn't used elsewhere during it.
    unsafe { EnumWindows(Some(look), &mut pids as *mut Vec<u32> as LPARAM) };
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// SAFETY: `pids` must point to a `Vec<u32>` that nothing else is using.
unsafe extern "system" fn look(window: HWND, pids: LPARAM) -> BOOL {
    // SAFETY: these take any window handle, even one that has just closed, and `pids` is as promised above.
    unsafe {
        if IsWindowVisible(window) != 0 && IsHungAppWindow(window) != 0 && !is_ghost(window) {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if pid != 0 {
                (*(pids as *mut Vec<u32>)).push(pid);
            }
        }
    }
    1
}

/// Windows covers a frozen window with a "Ghost" window of its own, which belongs to another process.
fn is_ghost(window: HWND) -> bool {
    let mut class = [0u16; 16];
    // SAFETY: `class` is as long as stated.
    let n = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    class[..n.max(0) as usize].iter().copied().eq("Ghost".encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glance_refreshes_the_totals_and_keeps_the_processes() {
        let mut s = Sampler::new();
        let first = s.read();
        std::thread::sleep(Duration::from_millis(300));
        let g = s.glance();
        assert!(Arc::ptr_eq(&first.procs, &g.procs) && !g.procs.is_empty());
        assert!(g.totals.cpu > 0.0 && g.totals.cpu <= 100.0 && g.totals.memory > 0);
        assert!(!Arc::ptr_eq(&first.procs, &s.read().procs));
    }

    #[test]
    #[ignore = "prints this PC's own figures"]
    fn cost_of_each_part() {
        let mut s = Sampler::new();
        std::thread::sleep(Duration::from_millis(1500));
        for _ in 0..3 {
            s.read();
        }
        let used = || {
            let mut t = [FILETIME::default(); 4];
            let [a, b, kernel, user] = &mut t;
            // SAFETY: this handle stands for the calling thread, and Windows writes only to the four times.
            unsafe { windows_sys::Win32::System::Threading::GetThreadTimes(windows_sys::Win32::System::Threading::GetCurrentThread(), a, b, kernel, user) };
            f64::from(t[2].dwLowDateTime.wrapping_add(t[3].dwLowDateTime)) / 1e4
        };
        // Windows counts a thread's time in steps of about 15 ms, so this needs many goes.
        let time = |name: &str, f: &mut dyn FnMut()| {
            let (from, clock) = (used(), Instant::now());
            (0..150).for_each(|_| f());
            println!("{name}: {:.2} ms of CPU, {:.2} ms by the clock", (used() - from) / 150.0, clock.elapsed().as_secs_f64() * 1e3 / 150.0);
        };
        time("list", &mut || drop(s.lister.list()));
        time("gpu", &mut || drop(s.gpu.read()));
        time("frozen", &mut || drop(frozen()));
        time("memory", &mut || drop(memory()));
        time("times", &mut || { times(); });
        time("glance", &mut || drop(s.glance()));
    }
    use std::sync::atomic::{AtomicBool, Ordering};

    fn raw(pid: u32, started: i64, cpu_time: u64) -> Raw {
        let id = ProcId { pid, started };
        Raw { id, parent: 0, name: String::new(), path: None, session: 1, cpu_time, memory: 0, committed: 0, io: 0, faults: 0 }
    }

    fn named(all: &[(&str, f64)]) -> Vec<(String, f64)> {
        all.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    const SECOND: u64 = 10_000_000;

    #[test]
    fn cpu_is_the_change_as_a_share_of_the_whole_pc() {
        let before = HashMap::from([(ProcId { pid: 8, started: 1 }, 5 * SECOND)]);
        let wall = Duration::from_secs(2);
        assert_eq!(cpu(&raw(8, 1, 7 * SECOND), &before, wall, 4), 25.0);
        assert_eq!(cpu(&raw(9, 1, SECOND), &before, wall, 4), 12.5, "new process");
        assert_eq!(cpu(&raw(8, 2, SECOND), &before, wall, 4), 12.5, "same PID, another process");
    }

    #[test]
    fn cpu_stays_between_0_and_100() {
        let before = HashMap::from([(ProcId { pid: 8, started: 1 }, 5 * SECOND)]);
        assert_eq!(cpu(&raw(8, 1, 500 * SECOND), &before, Duration::from_secs(1), 4), 100.0);
        assert_eq!(cpu(&raw(8, 1, SECOND), &before, Duration::from_secs(1), 4), 0.0, "time went backwards");
        assert_eq!(cpu(&raw(9, 1, SECOND), &before, Duration::ZERO, 4), 0.0);
    }

    #[test]
    fn total_cpu_is_the_time_not_idle() {
        let t = |idle, all| Times { idle, all };
        assert_eq!(total_cpu(t(100, 1000), t(175, 1100)), 25.0);
        assert_eq!(total_cpu(t(100, 1000), t(300, 1100)), 0.0);
        assert_eq!(total_cpu(t(100, 1000), t(100, 1000)), 0.0);
    }

    #[test]
    fn engine_names() {
        let e = |low, card, number| Engine { luid: (0, low), card, number };
        assert_eq!(engine("pid_1234_luid_0x00000000_0x0000D1B2_phys_0_eng_3_engtype_3D"), Some((1234, e(0xD1B2, 0, 3))));
        assert_eq!(engine("pid_4_luid_0x00000000_0x0000d1b2_phys_1_eng_12_engtype_Compute_0"), Some((4, e(0xD1B2, 1, 12))));
        assert_eq!(engine("pid_4_luid_0x00000000_0x00000001_phys_0_eng_2_engtype_"), Some((4, e(1, 0, 2))));
        assert_eq!(engine("pid_4_luid_0x00000000_0x00000001_phys_0_eng_2_engtype_High Priority 3D#1"), Some((4, e(1, 0, 2))));
        assert_eq!(engine("pid_4_luid_0x00000000_0x00000001_phys_0_eng_2#1"), Some((4, e(1, 0, 2))));
        for odd in [
            "",
            "_Total",
            "pid_",
            "pid_x_luid_0x0_0x1_phys_0_eng_2",
            "pid_-1_luid_0x0_0x1_phys_0_eng_2",
            "pid_99999999999_luid_0x0_0x1_phys_0_eng_2",
            "pid_4_luid_0x0_phys_0_eng_2",
            "pid_4_luid_0x0_0xZZ_phys_0_eng_2",
            "pid_4_luid_0x0_0x1_phys_0_eng_",
            "pid_4_luid_0x0_0x1_phys_0",
        ] {
            assert_eq!(engine(odd), None, "{odd}");
        }
    }

    #[test]
    fn gpu_use_is_the_busiest_engine() {
        let (by_pid, total) = engine_use(&named(&[
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 20.0),
            ("pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 5.0),
            ("pid_1_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 24.0),
            ("pid_2_luid_0x0_0x1_phys_0_eng_1_engtype_Copy", 12.0),
            ("pid_3_luid_0x0_0x2_phys_0_eng_1_engtype_Copy", 30.0),
            ("pid_4_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 0.04),
            ("nonsense", 99.0),
        ]));
        assert_eq!(by_pid, HashMap::from([(1, 25.0), (2, 12.0), (3, 30.0)]));
        assert_eq!(total, Some(36.0));
    }

    #[test]
    fn gpu_totals_at_the_edges() {
        let over = named(&[("pid_1_luid_0x0_0x1_phys_0_eng_0", 80.0), ("pid_2_luid_0x0_0x1_phys_0_eng_0", 70.0)]);
        assert_eq!(engine_use(&over).1, Some(100.0));
        assert_eq!(engine_use(&named(&[("pid_1_luid_0x0_0x1_phys_0_eng_0", 0.0)])), (HashMap::new(), Some(0.0)));
        assert_eq!(engine_use(&[]), (HashMap::new(), None));
    }

    #[test]
    fn two_real_readings() {
        let start = Instant::now();
        let mut s = Sampler::new();
        let opening = start.elapsed();
        let first = s.read();
        assert!(first.procs.len() > 50 && first.procs.iter().all(|p| p.cpu == 0.0 && p.gpu.is_none()));
        assert!(first.totals.cpu == 0.0 && first.totals.gpu.is_none());

        let stop = AtomicBool::new(false);
        let (second, took) = std::thread::scope(|t| {
            t.spawn(|| while !stop.load(Ordering::Relaxed) {});
            std::thread::sleep(Duration::from_secs(1));
            let start = Instant::now();
            let r = s.read();
            stop.store(true, Ordering::Relaxed);
            (r, start.elapsed())
        });
        let t = &second.totals;
        let me = second.procs.iter().find(|p| p.raw.id.pid == std::process::id()).expect("not listed");
        println!("new {opening:?}, read {took:?}, this test {}%, frozen {:?}\n{t:?}", me.cpu, second.frozen);

        // One busy thread is one processor's share. Less when the PC is busy with other things.
        assert!(me.cpu > 20.0 / s.processors as f32, "{}", me.cpu);
        assert!(t.cpu > 0.0 && t.cpu <= 100.0 && (0.0..=t.cpu).contains(&t.other_cpu));
        assert!(t.memory > 0 && t.memory < t.memory_all && t.committed > 0 && t.committed <= t.commit_limit);
        assert!(t.gpu.is_none_or(|g| (0.0..=100.0).contains(&g)));
        assert!(second.procs.iter().all(|p| p.gpu.is_none_or(|g| g > 0.0 && g <= 100.0)));
    }
}
