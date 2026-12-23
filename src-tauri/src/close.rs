//! Closes programs. The only file that ends anything.
//!
//! `check` does all the deciding and can't end a process. `end` is the only function that can, and it runs `check` first.

use crate::list::Lister;
use crate::model::{Group, Outcome, ProcId, Raw};
use crate::safety::{self, Handle, Judge};
use std::collections::HashSet;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, FILETIME, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// How long programs get to close after being asked.
const ASKED: Duration = Duration::from_secs(5);
/// How long helpers get to end by themselves once their program has gone.
const HELPERS: Duration = Duration::from_millis(500);
/// How long Windows gets to finish ending something.
const ENDED: Duration = Duration::from_secs(2);
const RESTART: Duration = Duration::from_secs(1);

/// Why a process won't be closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// It ended, or the PID now belongs to another process.
    Gone,
    /// This app is running as administrator.
    AppElevated,
    Essential,
    NeedsAdmin,
    /// A check failed or two answers disagree.
    Unsure,
}

/// A process that passed every check, and the handle it passed them on.
pub struct Verified {
    handle: Handle,
    raw: Raw,
}

impl Verified {
    fn ended(&self) -> bool {
        // SAFETY: the handle is open and may be waited on. Zero means don't wait.
        unsafe { WaitForSingleObject(self.handle.raw(), 0) == WAIT_OBJECT_0 }
    }
}

/// Whether this process may be closed. Closes nothing.
#[cfg(test)]
pub fn check(id: ProcId) -> Result<Verified, Why> {
    check_with(&mut Lister::new(), id)
}

fn check_with(lister: &mut Lister, id: ProcId) -> Result<Verified, Why> {
    check_in(&lister.list(), id)
}

/// Uses a list that was just made. Everything but the parents and the session is read from Windows again.
fn check_in(all: &[Raw], id: ProcId) -> Result<Verified, Why> {
    if safety::elevated() {
        return Err(Why::AppElevated);
    }
    if all.is_empty() {
        return Err(Why::Unsure);
    }
    let raw = all.iter().find(|p| p.id == id).ok_or(Why::Gone)?;
    let refusal = |g| match g {
        Group::Essential => Err(Why::Essential),
        Group::NeedsAdmin => Err(Why::NeedsAdmin),
        Group::Program => Ok(()),
    };
    let handle = match Handle::open(id.pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) {
        Ok(h) => h,
        Err(ERROR_ACCESS_DENIED) => {
            refusal(Judge::new().one(raw, all, None))?;
            return Err(Why::Unsure);
        }
        Err(_) => return Err(Why::Gone),
    };
    // From here on the PID can't be reused, because the handle keeps it taken.
    if !handle.is(id) {
        return Err(Why::Gone);
    }
    // SAFETY: the handle is open and may be waited on. Zero means don't wait.
    match unsafe { WaitForSingleObject(handle.raw(), 0) } {
        WAIT_TIMEOUT => {}
        WAIT_OBJECT_0 => return Err(Why::Gone),
        _ => return Err(Why::Unsure),
    }
    // Reads the critical flag, account and admin state from this handle, then runs every rule.
    refusal(Judge::new().one(raw, all, Some(&handle)))?;
    let same_path = raw.path.as_deref().and_then(device_path).zip(path(&handle)).is_some_and(|(a, b)| a.to_lowercase() == b.to_lowercase());
    if !same_path {
        return Err(Why::Unsure);
    }
    Ok(Verified { handle, raw: raw.clone() })
}

/// The path Windows recorded when the process started, such as "\Device\HarddiskVolume3\a.exe". The list uses the same one.
/// The drive letter form follows renames instead, so a program that updated itself while running would never match.
fn path(h: &Handle) -> Option<String> {
    let (mut out, mut n) = (vec![0u16; 32767], 32767);
    // SAFETY: `out` is as long as `n` says, and Windows sets `n` to what it wrote.
    let ok = unsafe { QueryFullProcessImageNameW(h.raw(), PROCESS_NAME_NATIVE, out.as_mut_ptr(), &mut n) };
    (ok != 0).then(|| String::from_utf16_lossy(&out[..n as usize]))
}

/// Turns "C:\a.exe" into Windows' own name for it.
fn device_path(path: &str) -> Option<String> {
    let (drive, rest) = path.split_at_checked(2)?;
    let (name, mut out) = (drive.encode_utf16().chain([0]).collect::<Vec<_>>(), [0u16; 512]);
    // SAFETY: `name` ends in a zero and `out` is as long as stated.
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) };
    let end = out.iter().position(|c| *c == 0)?;
    (n > 0).then(|| String::from_utf16_lossy(&out[..end]) + rest)
}

/// Checks a process again and ends it through the handle that passed.
fn end(lister: &mut Lister, id: ProcId) -> Result<(), Why> {
    let v = check_with(lister, id)?;
    // SAFETY: the handle is open with the right to end it, and `check_with` just confirmed which process it is.
    // Failure needs no handling here: the process is still running, and gets counted so.
    unsafe { TerminateProcess(v.handle.raw(), 1) };
    Ok(())
}

/// Waits until all of these have ended or the time is up. True if all ended.
fn wait<'a>(on: impl Iterator<Item = &'a Verified> + Clone, up_to: Duration) -> bool {
    let from = Instant::now();
    loop {
        if on.clone().all(Verified::ended) {
            return true;
        }
        if from.elapsed() >= up_to {
            return false;
        }
        sleep(Duration::from_millis(25));
    }
}

fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(w: HWND, to: LPARAM) -> i32 {
        // SAFETY: `to` is the Vec below, which outlives the call to EnumWindows.
        unsafe { (*(to as *mut Vec<HWND>)).push(w) };
        1
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: `add` runs only during this call, while `all` is alive and otherwise unused.
    unsafe { EnumWindows(Some(add), &mut all as *mut Vec<HWND> as LPARAM) };
    all
}

fn owner(w: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a window that has gone leaves `pid` at 0.
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    pid
}

/// The process whose window this is. A Store app's window belongs to Windows' ApplicationFrameHost, with the app's own
/// window inside it. Without this such an app would look windowless, and be ended without being asked.
fn app_of(w: HWND) -> u32 {
    let mut name = [0u16; 32];
    // SAFETY: `name` is as long as stated, and a window that has gone only makes this fail.
    let n = unsafe { GetClassNameW(w, name.as_mut_ptr(), name.len() as i32) }.max(0) as usize;
    if String::from_utf16_lossy(&name[..n]) != "ApplicationFrameWindow" {
        return owner(w);
    }
    let class: Vec<u16> = "Windows.UI.Core.CoreWindow\0".encode_utf16().collect();
    // SAFETY: `class` ends in a zero, and null means any title and starting from the first.
    let inner = unsafe { FindWindowExW(w, std::ptr::null_mut(), class.as_ptr(), std::ptr::null()) };
    if inner.is_null() { 0 } else { owner(inner) }
}

/// Whether this is a visible window that belongs to its process. Windows reports a console window as belonging to the
/// program inside it, but it is really conhost's, and closing it would end everything in that console.
fn counts(w: HWND) -> bool {
    let mut name = [0u16; 64];
    // SAFETY: `name` is as long as stated, and a window that has gone only makes these fail.
    let (seen, n) = unsafe { (IsWindowVisible(w) != 0, GetClassNameW(w, name.as_mut_ptr(), name.len() as i32)) };
    let class = String::from_utf16_lossy(&name[..n.max(0) as usize]);
    seen && n > 0 && class != "ConsoleWindowClass" && class != "PseudoConsoleWindow"
}

/// Asks every target that has a window to close, and returns the PIDs of those that have one.
fn ask(live: &[Verified]) -> HashSet<u32> {
    let mut asked = HashSet::new();
    for w in windows() {
        let pid = app_of(w);
        let Some(v) = live.iter().find(|v| v.raw.id.pid == pid) else { continue };
        if !counts(w) {
            continue;
        }
        asked.insert(pid);
        // A disabled window is waiting on a dialog of its own, which gets asked instead.
        // SAFETY: takes no pointers. A window that has gone gives 0.
        let disabled = unsafe { GetWindowLongPtrW(w, GWL_STYLE) } as u32 & WS_DISABLED != 0;
        // The open handle keeps the PID from being reused, so this PID can only mean the checked process.
        if !disabled && !v.ended() && app_of(w) == pid {
            // SAFETY: takes no pointers. A window that has gone only makes it fail.
            unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
        }
    }
    asked
}

/// Ends these, the top process first, then sweeps once for what's left. Returns any that no longer pass the checks.
fn end_all(lister: &mut Lister, live: &[Verified]) -> HashSet<ProcId> {
    let mut refused = HashSet::new();
    let mut go = |id| {
        if let Err(why) = end(lister, id) {
            if why != Why::Gone {
                refused.insert(id);
            }
        }
    };
    let top = |v: &&Verified| !live.iter().any(|q| q.raw.id.pid == v.raw.parent && q.raw.id.started <= v.raw.id.started && q.raw.id != v.raw.id);
    live.iter().filter(top).filter(|v| !v.ended()).for_each(|v| go(v.raw.id));
    wait(live.iter().filter(top), ENDED);
    wait(live.iter(), HELPERS);
    live.iter().filter(|v| !v.ended()).for_each(|v| go(v.raw.id));
    wait(live.iter(), ENDED);
    refused
}

/// Closes these processes and says what came of it. Can take over 10 seconds, so it needs its own thread.
///
/// Without `force`, programs with a window are asked to close and left alone if they don't. Their helpers then stay too.
pub fn close(targets: &[ProcId], force: bool) -> Outcome {
    let mut out = Outcome::default();
    let mut ids = targets.to_vec();
    ids.sort_by_key(|i| (i.started, i.pid));
    ids.dedup();
    if safety::elevated() {
        out.refused = ids.len() as u32;
        return out;
    }

    let mut lister = Lister::new();
    let all = lister.list();
    let before: HashSet<ProcId> = all.iter().map(|p| p.id).collect();
    // These handles stay open to the end, so none of the PIDs can be reused in the meantime.
    // One list serves them all, because listing takes 20 to 60 ms. `end` lists again for each one it ends.
    let mut live = vec![];
    for id in ids {
        match check_in(&all, id) {
            Ok(v) => live.push(v),
            Err(Why::Gone) => out.gone += 1,
            Err(_) => out.refused += 1,
        }
    }
    if live.is_empty() {
        return out;
    }

    let began = now();
    let asked = if force { HashSet::new() } else { ask(&live) };
    let went = wait(live.iter().filter(|v| asked.contains(&v.raw.id.pid)), ASKED);
    let mut refused = HashSet::new();
    if went {
        if !asked.is_empty() {
            wait(live.iter(), HELPERS);
        }
        refused = end_all(&mut lister, &live);
    }

    let mut paths = HashSet::new();
    let mut open = HashSet::new();
    for v in &live {
        if v.ended() {
            out.closed += 1;
            paths.extend(v.raw.path.as_deref().map(str::to_lowercase));
        } else {
            open.insert(v.raw.id);
            if refused.contains(&v.raw.id) { out.refused += 1 } else { out.still_open += 1 }
        }
    }
    if out.closed > 0 {
        sleep(RESTART);
        let all = lister.list();
        let map = safety::by_pid(&all);
        // A new helper of a target that is still open isn't a restart.
        out.restarted = all.iter().any(|p| {
            p.id.started >= began
                && !before.contains(&p.id)
                && p.path.as_deref().is_some_and(|x| paths.contains(&x.to_lowercase()))
                && !safety::ancestors(p, &map).iter().any(|q| open.contains(&q.id))
        });
    }
    out
}

/// The time now, counted like a process's start time.
fn now() -> i64 {
    let mut t = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: Windows writes only to `t`.
    unsafe { GetSystemTimeAsFileTime(&mut t) };
    (t.dwHighDateTime as i64) << 32 | t.dwLowDateTime as i64
}

/// `close` is called here only on processes these tests started, from a copy of the test program under its own name.
/// Anything else gets `check` only.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    const ROLE: &str = "ICPU_TEST_CHILD";

    /// What the copies run. Does nothing unless a test started it, and ends by itself after a minute.
    #[test]
    #[ignore = "run by the other tests"]
    fn child() {
        let Ok(role) = std::env::var(ROLE) else { return };
        let from = Instant::now();
        let minute = Duration::from_secs(60);
        if role == "plain" {
            return sleep(minute);
        }
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: the class name ends in a zero, and the window is used only on this thread.
        unsafe {
            let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP | WS_VISIBLE, -9000, -9000, 50, 50, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            assert!(!w.is_null());
            let mut m: MSG = std::mem::zeroed();
            while IsWindow(w) != 0 && from.elapsed() < minute {
                while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if m.message != WM_CLOSE || role != "stubborn" {
                        DispatchMessageW(&m);
                    }
                }
                sleep(Duration::from_millis(10));
            }
        }
    }

    /// A temporary folder with one copy, and the processes started from it. Ends them when dropped, also when a test fails.
    struct Copy {
        dir: PathBuf,
        exe: PathBuf,
        running: Mutex<Vec<Child>>,
    }

    impl Copy {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let name = format!("icpu-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(&name);
            std::fs::create_dir(&dir).unwrap();
            let exe = dir.join(name + ".exe");
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
            Self { dir, exe, running: Mutex::default() }
        }

        fn start(&self, role: &str) -> ProcId {
            let c = Command::new(&self.exe)
                .args(["close::tests::child", "--exact", "--ignored"])
                .env(ROLE, role)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let pid = c.id();
            self.running.lock().unwrap().push(c);
            let from = Instant::now();
            while role != "plain" && !windows().into_iter().any(|w| owner(w) == pid && counts(w)) {
                assert!(from.elapsed() < Duration::from_secs(20), "no window");
                sleep(Duration::from_millis(20));
            }
            let id = Lister::new().list().into_iter().find(|p| p.id.pid == pid).expect("not listed").id;
            assert!(self.runs(id));
            id
        }

        fn runs(&self, id: ProcId) -> bool {
            self.running.lock().unwrap().iter_mut().any(|c| c.id() == id.pid && c.try_wait().unwrap().is_none())
        }
    }

    impl Drop for Copy {
        fn drop(&mut self) {
            for c in self.running.get_mut().unwrap_or_else(|e| e.into_inner()) {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn why(id: ProcId) -> Option<Why> {
        check(id).err()
    }

    #[test]
    fn a_child_closes() {
        let c = Copy::new();
        let id = c.start("plain");
        assert_eq!(why(id), None);
        assert!(c.runs(id), "check must not close it");
        assert_eq!(close(&[id, id], false), Outcome { closed: 1, ..Default::default() });
        assert!(!c.runs(id));
        assert_eq!(close(&[id], true), Outcome { gone: 1, ..Default::default() });
    }

    #[test]
    fn a_wrong_start_time_is_gone() {
        let c = Copy::new();
        let id = c.start("plain");
        let wrong = ProcId { started: id.started - 1, ..id };
        assert_eq!(why(wrong), Some(Why::Gone));
        // Opening the next PID opens the same process, which is why the handle's own PID is compared.
        assert_eq!(why(ProcId { pid: id.pid + 1, ..id }), Some(Why::Gone));
        assert_eq!(close(&[wrong], true), Outcome { gone: 1, ..Default::default() });
        assert!(c.runs(id));
    }

    #[test]
    fn several_close_together() {
        let c = Copy::new();
        let ids: Vec<_> = (0..6).map(|_| c.start("plain")).collect();
        assert_eq!(close(&ids, false), Outcome { closed: 6, ..Default::default() });
    }

    #[test]
    fn a_polite_window_closes_and_its_helper_follows() {
        let c = Copy::new();
        let ids = [c.start("polite"), c.start("plain")];
        assert_eq!(close(&ids, false), Outcome { closed: 2, ..Default::default() });
        // Asked, not ended: an ended one would have exit code 1.
        assert_eq!(c.running.lock().unwrap()[0].wait().unwrap().code(), Some(0));
    }

    #[test]
    fn a_stubborn_window_stays_until_forced() {
        let c = Copy::new();
        let ids = [c.start("stubborn"), c.start("plain")];
        assert_eq!(close(&ids, false), Outcome { still_open: 2, ..Default::default() });
        assert!(ids.iter().all(|i| c.runs(*i)), "the window and its helper must both stay");
        assert_eq!(close(&ids, true), Outcome { closed: 2, ..Default::default() });
    }

    /// A busy PC can take over a second to start the copy again, too late for `close` to see. Such a turn proves nothing
    /// and is tried again.
    #[test]
    fn a_restart_is_noticed() {
        for _ in 0..5 {
            let c = Copy::new();
            let id = c.start("plain");
            let (out, again, back) = std::thread::scope(|s| {
                let again = s.spawn(|| {
                    let from = Instant::now();
                    while c.runs(id) && from.elapsed() < Duration::from_secs(20) {
                        sleep(Duration::from_millis(20));
                    }
                    c.start("plain")
                });
                let out = close(&[id], false);
                let back = now();
                (out, again.join().unwrap(), back)
            });
            // `close` made its last list at most this long before it returned.
            let early = back - again.started;
            println!("started again {} ms before close returned", early / 10_000);
            if early > 3_000_000 {
                assert_eq!(out, Outcome { closed: 1, restarted: true, ..Default::default() });
                return;
            }
        }
        panic!("the copy never started again in time");
    }

    /// Only `check` here. These are real processes.
    #[test]
    fn protected_processes_are_refused() {
        let all = Lister::new().list();
        let find = |name: &str| all.iter().find(|p| p.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("no {name}")).id;
        for name in ["explorer", "svchost", "csrss", "lsass", "winlogon", "services", "dwm", "sihost", "System"] {
            assert_eq!(why(find(name)), Some(Why::Essential), "{name}");
        }
        let me = all.iter().find(|p| p.id.pid == std::process::id()).unwrap().id;
        assert_eq!(why(me), Some(Why::Essential));
    }

    /// Only `check` here. These are real processes.
    #[test]
    fn everything_outside_programs_is_refused() {
        let mut lister = Lister::new();
        let all = lister.list();
        let groups = Judge::new().groups(&all);
        let (mut tried, from) = (0, Instant::now());
        for p in all.iter().filter(|p| groups[&p.id] != Group::Program) {
            let want = if groups[&p.id] == Group::Essential { Why::Essential } else { Why::NeedsAdmin };
            let got = check_with(&mut lister, p.id).err();
            // One that failed its first reading may have ended since.
            assert!(got == Some(want) || got == Some(Why::Gone), "{} {got:?}, wanted {want:?}", p.name);
            tried += 1;
        }
        println!("{tried} refused, {:?} each", from.elapsed() / tried);
    }

    /// Only `check` here. These are real processes.
    #[test]
    #[ignore = "prints this PC's own figures"]
    fn live_programs_pass_the_check() {
        let mut lister = Lister::new();
        let all = lister.list();
        let groups = Judge::new().groups(&all);
        let mut n = 0;
        for p in all.iter().filter(|p| groups[&p.id] == Group::Program) {
            match check_with(&mut lister, p.id) {
                Ok(_) => n += 1,
                Err(why) => println!("{} {}: {why:?}", p.name, p.id.pid),
            }
        }
        println!("{n} programs pass");
    }

    /// Opens Calculator, and only ever touches the one it opened.
    #[test]
    #[ignore = "opens a window"]
    fn a_store_app_is_asked_to_close() {
        let calculators = || Lister::new().list().into_iter().filter(|p| p.name.eq_ignore_ascii_case("CalculatorApp")).map(|p| p.id).collect::<Vec<_>>();
        assert!(calculators().is_empty(), "Calculator is already open, so this test won't touch it");
        std::process::Command::new("explorer.exe").arg("calculator:").spawn().unwrap();
        let from = Instant::now();
        let asked = loop {
            sleep(Duration::from_millis(500));
            let live: Vec<_> = calculators().into_iter().filter_map(|id| check(id).ok()).collect();
            // Until it has finished starting, its window stands alone and ignores being asked.
            let framed = windows().into_iter().any(|w| live.iter().any(|v| v.raw.id.pid == app_of(w) && app_of(w) != owner(w)));
            if framed {
                sleep(Duration::from_secs(4));
            }
            if framed && !ask(&live).is_empty() {
                break live;
            }
            assert!(from.elapsed() < Duration::from_secs(40), "found no window to ask");
        };
        // Nothing here ends it by force.
        assert!(wait(asked.iter(), Duration::from_secs(10)));
    }
}
