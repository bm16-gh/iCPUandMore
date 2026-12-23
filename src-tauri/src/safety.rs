//! Decides which processes may be closed. Nothing else in the app decides that, and nothing here closes anything.

use crate::model::{Group, ProcId, Raw};
use std::collections::{HashMap, HashSet};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, APPMODEL_ERROR_NO_PACKAGE, ERROR_ACCESS_DENIED, ERROR_MORE_DATA, FILETIME, HANDLE};
use windows_sys::Win32::Security::{GetLengthSid, GetTokenInformation, TokenElevation, TokenUser, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
use windows_sys::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::System::Threading::*;

const WEBVIEW: &str = "msedgewebview2";

/// What Windows answered when asked for a right to a process.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Allowed,
    Refused,
    /// Some other failure, such as the process having just ended.
    Failed,
}

/// Where a program's file is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Protected,
    /// In the Windows folder, but on the list of tools that are let through in your own session.
    Tool,
    Elsewhere,
}

/// Everything the rules look at. None means the check failed.
#[derive(Clone, Debug)]
pub struct Facts<'a> {
    pub pid: u32,
    pub name: &'a str,
    /// None when there is no full path.
    pub place: Option<Place>,
    /// This app, or a WebView2 process that descends from it.
    pub ours: bool,
    pub critical: Option<bool>,
    /// One of Windows' own packages.
    pub windows_package: Option<bool>,
    pub own_session: bool,
    /// For WebView2, the group of the process that started it. None when that process is gone.
    pub above: Option<Group>,
    pub service: Option<bool>,
    pub query: Access,
    pub close: Access,
    pub elevated: Option<bool>,
    pub own_account: Option<bool>,
}

/// The rules, in the plan's order. The first match wins.
pub fn rule(f: &Facts) -> Group {
    use Group::*;
    // 1
    if ["vmmem", "vmmemwsl"].iter().any(|n| f.name.eq_ignore_ascii_case(n)) {
        return NeedsAdmin;
    }
    // 2
    let Some(place) = f.place else { return Essential };
    // 2, 3, 4
    if f.pid == 0 || f.pid == 4 || f.ours || f.critical == Some(true) {
        return Essential;
    }
    // 5
    if place == Place::Protected || f.windows_package == Some(true) || (place == Place::Tool && !f.own_session) {
        return Essential;
    }
    // 6. When that app is a program, the WebView2 process must still pass the rest itself.
    if f.name.eq_ignore_ascii_case(WEBVIEW) {
        match f.above {
            Some(Program) => {}
            Some(other) => return other,
            None => return Essential,
        }
    }
    // 7
    if f.service == Some(true) || f.query == Access::Refused || f.close == Access::Refused || f.elevated == Some(true) || f.own_account == Some(false) {
        return NeedsAdmin;
    }
    // 8
    let every_check_worked = f.own_session
        && f.own_account == Some(true)
        && f.elevated == Some(false)
        && f.critical == Some(false)
        && f.service == Some(false)
        && f.windows_package == Some(false)
        && f.query == Access::Allowed
        && f.close == Access::Allowed;
    if every_check_worked {
        return Program;
    }
    // 9
    Essential
}

/// A handle that closes itself.
pub struct Handle(HANDLE);

impl Handle {
    /// Err holds Windows' error number.
    pub fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Result<Self, u32> {
        // SAFETY: takes no pointers. The error is read before anything else can change it.
        unsafe {
            let h = OpenProcess(rights, 0, pid);
            if h.is_null() { Err(GetLastError()) } else { Ok(Self(h)) }
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }

    /// Whether this is that very process. Opening a PID that isn't a multiple of 4 can open its neighbour.
    pub fn is(&self, id: ProcId) -> bool {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut made, mut a, mut b, mut c) = (zero, zero, zero, zero);
        // SAFETY: the handle is open, and Windows writes only to the four times.
        let ok = unsafe { GetProcessId(self.0) == id.pid && GetProcessTimes(self.0, &mut made, &mut a, &mut b, &mut c) != 0 };
        ok && ((made.dwHighDateTime as i64) << 32 | made.dwLowDateTime as i64) == id.started
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this struct owns the handle, so nothing else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

/// Facts that stay the same for as long as a process runs.
#[derive(Clone, Copy)]
struct Known {
    place: Option<Place>,
    critical: Option<bool>,
    windows_package: Option<bool>,
    query: Access,
    close: Access,
    elevated: Option<bool>,
    own_account: Option<bool>,
}

/// Whether a token has admin rights, and the bytes of its user's SID.
fn token(process: HANDLE) -> (Option<bool>, Option<Vec<u8>>) {
    let mut t = null_mut();
    // SAFETY: Windows writes the token's handle to `t`.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut t) } == 0 {
        return (None, None);
    }
    let t = Handle(t);
    let (mut up, mut n) = (TOKEN_ELEVATION { TokenIsElevated: 0 }, 0);
    // SAFETY: `up` is the struct this question fills, and its true size is given.
    let ok = unsafe { GetTokenInformation(t.0, TokenElevation, (&mut up as *mut TOKEN_ELEVATION).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n) };
    let elevated = (ok != 0).then_some(up.TokenIsElevated != 0);
    // A SID is at most 68 bytes, so this has room for the struct and the SID after it.
    let mut room = [0u64; 32];
    // SAFETY: `room` is aligned for TOKEN_USER and its true size is given. On success its SID lies inside `room`.
    let user = unsafe {
        (GetTokenInformation(t.0, TokenUser, room.as_mut_ptr().cast(), size_of_val(&room) as u32, &mut n) != 0).then(|| {
            let sid = (*room.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
        })
    };
    (elevated, user)
}

/// Whether this app is running as administrator. Counts as yes when Windows won't say, so that nothing gets closed.
pub fn elevated() -> bool {
    static UP: OnceLock<bool> = OnceLock::new();
    // SAFETY: this handle stands for the app itself and needs no closing.
    *UP.get_or_init(|| token(unsafe { GetCurrentProcess() }).0.unwrap_or(true))
}

/// The protected folders and the tools let through, in lower case.
struct Places {
    /// Each ends in a backslash, so only whole folder names match.
    folders: Vec<String>,
    tools: HashSet<String>,
}

impl Places {
    /// None if Windows won't say where its own folder is. Everything then counts as protected.
    fn new() -> Option<Self> {
        let mut out = [0u16; 300];
        // SAFETY: `out` is as long as stated.
        let n = unsafe { GetSystemWindowsDirectoryW(out.as_mut_ptr(), out.len() as u32) } as usize;
        if n < 3 || n >= out.len() {
            return None;
        }
        let win = String::from_utf16_lossy(&out[..n]).trim_end_matches('\\').to_lowercase();
        let drive = win.get(..2)?.to_owned();
        // The usual spots as well as what the environment says, which anything starting this app could have changed.
        let spots = |vars: &[&str], usual: &[&str]| -> HashSet<String> {
            let said = vars.iter().filter_map(|v| std::env::var(v).ok()).map(|v| v.trim_end_matches('\\').to_lowercase());
            said.filter(|v| !v.is_empty()).chain(usual.iter().map(|u| format!("{drive}\\{u}"))).collect()
        };
        let mut folders = vec![format!("{win}\\"), format!("{drive}\\$windows.~bt\\"), format!("{drive}\\$windows.~ws\\")];
        for p in spots(&["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"], &["program files", "program files (x86)"]) {
            folders.extend(["windows defender", "windows defender advanced threat protection", "common files\\microsoft shared\\ink"].map(|f| format!("{p}\\{f}\\")));
        }
        for p in spots(&["ProgramData"], &["programdata"]) {
            folders.extend(["windows defender", "windows defender advanced threat protection"].map(|f| format!("{p}\\microsoft\\{f}\\")));
        }
        let mut tools = HashSet::from([format!("{win}\\notepad.exe"), format!("{win}\\py.exe")]);
        for d in ["system32", "syswow64"] {
            for t in ["cmd.exe", "windowspowershell\\v1.0\\powershell.exe", "notepad.exe", "mspaint.exe", "openssh\\ssh.exe", "curl.exe", "timeout.exe"] {
                tools.insert(format!("{win}\\{d}\\{t}"));
            }
        }
        Some(Self { folders, tools })
    }

    fn of(&self, path: &str) -> Place {
        let path = path.to_lowercase();
        if self.tools.contains(&path) {
            Place::Tool
        } else if self.folders.iter().any(|f| path.starts_with(f.as_str())) {
            Place::Protected
        } else {
            Place::Elsewhere
        }
    }
}

/// Spells out short names such as "PROGRA~1", which would slip past the folder check.
fn long(path: &str) -> String {
    if !path.contains('~') {
        return path.to_owned();
    }
    let (name, mut out) = (path.encode_utf16().chain([0]).collect::<Vec<_>>(), vec![0u16; 32767]);
    // SAFETY: `name` ends in a zero and `out` is as long as stated.
    let n = unsafe { GetLongPathNameW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    if n == 0 || n >= out.len() { path.to_owned() } else { String::from_utf16_lossy(&out[..n]) }
}

/// The process that started this one, if it still runs. An older PID that now belongs to a newer process doesn't count.
fn parent<'a>(p: &Raw, all: &HashMap<u32, &'a Raw>) -> Option<&'a Raw> {
    all.get(&p.parent).copied().filter(|q| q.id.started <= p.id.started && q.id != p.id)
}

/// Its parent, its parent's parent and so on, nearest first.
pub fn ancestors<'a>(p: &Raw, all: &HashMap<u32, &'a Raw>) -> Vec<&'a Raw> {
    let mut up: Vec<&Raw> = vec![];
    let mut at = parent(p, all);
    while let Some(q) = at {
        if q.id == p.id || up.iter().any(|u| u.id == q.id) {
            break;
        }
        up.push(q);
        at = parent(q, all);
    }
    up
}

pub fn by_pid(all: &[Raw]) -> HashMap<u32, &Raw> {
    all.iter().map(|p| (p.id.pid, p)).collect()
}

fn is_webview(p: &Raw) -> bool {
    p.name.eq_ignore_ascii_case(WEBVIEW)
}

/// For a WebView2 process, the PID of the app it belongs to. None for anything else, or when that app is gone.
pub fn host(p: &Raw, all: &HashMap<u32, &Raw>) -> Option<u32> {
    if !is_webview(p) {
        return None;
    }
    ancestors(p, all).into_iter().find(|q| !is_webview(q)).map(|q| q.id.pid)
}

/// One look at the PC, shared by every process judged in it.
struct Look<'a> {
    all: HashMap<u32, &'a Raw>,
    services: Option<HashSet<u32>>,
    session: Option<u32>,
}

pub struct Judge {
    account: Option<Vec<u8>>,
    places: Option<Places>,
    known: HashMap<ProcId, Known>,
    room: Vec<u64>,
}

impl Judge {
    pub fn new() -> Self {
        // SAFETY: this handle stands for the app itself and needs no closing.
        let account = token(unsafe { GetCurrentProcess() }).1;
        // Windows takes at most 256 KB here.
        Self { account, places: Places::new(), known: HashMap::new(), room: vec![0; 32 << 10] }
    }

    /// The group of every process in the list.
    pub fn groups(&mut self, all: &[Raw]) -> HashMap<ProcId, Group> {
        let look = self.look(all);
        self.known.retain(|id, _| look.all.get(&id.pid).is_some_and(|p| p.id == *id));
        let mut done = HashMap::with_capacity(all.len());
        for p in all {
            self.settle(p, &look, &mut done);
        }
        done
    }

    /// The group of one process, with nothing remembered from before. Its facts are read from `handle` when there is one.
    pub fn one(&mut self, p: &Raw, all: &[Raw], handle: Option<&Handle>) -> Group {
        let look = self.look(all);
        self.known.clear();
        if let Some(h) = handle {
            // The caller must have opened `handle` with the right to end the process.
            match self.ask(h, p, Access::Allowed) {
                Some(k) => self.known.insert(p.id, k),
                None => return Group::Essential,
            };
        }
        self.settle(p, &look, &mut HashMap::new())
    }

    fn look<'a>(&mut self, all: &'a [Raw]) -> Look<'a> {
        let all = by_pid(all);
        let session = all.get(&std::process::id()).map(|p| p.session);
        Look { all, services: self.services(), session }
    }

    fn settle(&mut self, p: &Raw, look: &Look, done: &mut HashMap<ProcId, Group>) -> Group {
        if let Some(g) = done.get(&p.id) {
            return *g;
        }
        // Stands until the real answer is known, so a loop of parents can't go round for ever.
        done.insert(p.id, Group::Essential);
        let (mut ours, mut above) = (p.id.pid == std::process::id(), None);
        if is_webview(p) {
            ours |= ancestors(p, &look.all).iter().any(|q| q.id.pid == std::process::id());
            above = parent(p, &look.all).map(|q| self.settle(q, look, done));
        }
        let k = self.known.get(&p.id).copied().or_else(|| {
            let k = self.read(p)?;
            self.known.insert(p.id, k);
            Some(k)
        });
        let k = k.unwrap_or(Known {
            place: self.place(p),
            critical: None,
            windows_package: None,
            query: Access::Failed,
            close: Access::Failed,
            elevated: None,
            own_account: None,
        });
        let g = rule(&Facts {
            pid: p.id.pid,
            name: &p.name,
            place: k.place,
            ours,
            critical: k.critical,
            windows_package: k.windows_package,
            own_session: look.session == Some(p.session),
            above,
            service: look.services.as_ref().map(|s| s.contains(&p.id.pid)),
            query: k.query,
            close: k.close,
            elevated: k.elevated,
            own_account: k.own_account,
        });
        done.insert(p.id, g);
        g
    }

    fn place(&self, p: &Raw) -> Option<Place> {
        let path = p.path.as_deref()?;
        Some(self.places.as_ref().map_or(Place::Protected, |w| w.of(&long(path))))
    }

    /// Opens a process and reads its facts. None when it couldn't be read for a reason that may pass.
    fn read(&self, p: &Raw) -> Option<Known> {
        match Handle::open(p.id.pid, PROCESS_QUERY_LIMITED_INFORMATION) {
            Ok(h) => {
                // Asks for the right only. The handle closes unused.
                let close = match Handle::open(p.id.pid, PROCESS_TERMINATE) {
                    Ok(_) => Access::Allowed,
                    Err(ERROR_ACCESS_DENIED) => Access::Refused,
                    Err(_) => return None,
                };
                self.ask(&h, p, close)
            }
            Err(ERROR_ACCESS_DENIED) => Some(Known {
                place: self.place(p),
                critical: None,
                windows_package: None,
                query: Access::Refused,
                close: Access::Refused,
                elevated: None,
                own_account: None,
            }),
            Err(_) => None,
        }
    }

    /// Reads the facts through an open handle. None if it isn't the process in `p`.
    fn ask(&self, h: &Handle, p: &Raw, close: Access) -> Option<Known> {
        if !h.is(p.id) {
            return None;
        }
        let mut yes = 0;
        // SAFETY: the handle is open, and Windows writes only to `yes`.
        let critical = (unsafe { IsProcessCritical(h.0, &mut yes) } != 0).then_some(yes != 0);
        let (mut name, mut n) = ([0u16; 300], 300u32);
        // SAFETY: `name` is as long as `n` says.
        let windows_package = match unsafe { GetPackageFamilyName(h.0, &mut n, name.as_mut_ptr()) } {
            0 => {
                let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                Some(String::from_utf16_lossy(&name[..end]).to_lowercase().ends_with("_cw5n1h2txyewy"))
            }
            APPMODEL_ERROR_NO_PACKAGE => Some(false),
            _ => None,
        };
        let (elevated, user) = token(h.0);
        let own_account = user.zip(self.account.as_ref()).map(|(a, b)| a == *b);
        Some(Known { place: self.place(p), critical, windows_package, query: Access::Allowed, close, elevated, own_account })
    }

    /// PIDs of running services. None if the list couldn't be read in full.
    fn services(&mut self) -> Option<HashSet<u32>> {
        // Every kind that runs as a program, including the ones Windows starts for each user.
        const KINDS: u32 = 0x30 | 0x40 | 0x80;
        // SAFETY: null asks for this PC's own list.
        let m = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE) };
        if m.is_null() {
            return None;
        }
        let (mut pids, mut from) = (HashSet::new(), 0);
        let whole = loop {
            let (mut more, mut n) = (0, 0);
            // SAFETY: `room` is that many bytes long and aligned for the structs. The error is read straight away.
            let error = unsafe {
                let ok = EnumServicesStatusExW(m, SC_ENUM_PROCESS_INFO, KINDS, SERVICE_ACTIVE, self.room.as_mut_ptr().cast(), (self.room.len() * 8) as u32, &mut more, &mut n, &mut from, null());
                if ok != 0 { 0 } else { GetLastError() }
            };
            if error != 0 && (error != ERROR_MORE_DATA || n == 0) {
                break false;
            }
            // SAFETY: Windows wrote `n` of these at the start of `room`.
            let got = unsafe { std::slice::from_raw_parts(self.room.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), n as usize) };
            pids.extend(got.iter().map(|s| s.ServiceStatusProcess.dwProcessId));
            if error == 0 {
                break true;
            }
        };
        // SAFETY: opened above and not used again.
        unsafe { CloseServiceHandle(m) };
        whole.then_some(pids)
    }
}

const SHELLS: [&str; 8] = ["cmd", "powershell", "pwsh", "bash", "sh", "zsh", "fish", "nu"];
const TERMINALS: [&str; 8] = ["windowsterminal", "mintty", "alacritty", "wezterm-gui", "conemu64", "conemu", "hyper", "tabby"];
const WSL: [&str; 6] = ["wsl", "wslhost", "wslrelay", "wslservice", "vmmem", "vmmemwsl"];
/// VPN programs without "vpn" in their names.
const VPNS: [&str; 14] = [
    "wireguard", "tailscale", "tailscale-ipn", "tailscaled", "cloudflare warp", "warp-svc", "pangpa", "pangps", "forticlient", "pia-client", "windscribe", "surfshark", "cyberghost", "zerotier_desktop_ui",
];

/// Extra lines for the question: what else stops, at most 3 lines. Counts what the targets started too.
pub fn warnings(targets: &[ProcId], all: &[Raw]) -> Vec<String> {
    let map = by_pid(all);
    let picked: HashSet<ProcId> = targets.iter().copied().collect();
    let hit: Vec<&Raw> = all.iter().filter(|p| picked.contains(&p.id) || ancestors(p, &map).iter().any(|q| picked.contains(&q.id))).collect();
    let is = |p: &Raw, names: &[&str]| names.iter().any(|n| p.name.eq_ignore_ascii_case(n));
    let any = |f: &dyn Fn(&str) -> bool| hit.iter().any(|p| f(&p.name.to_lowercase()));
    let mut out = vec![];

    if let Some(from) = map.get(&std::process::id()).and_then(|me| ancestors(me, &map).into_iter().find(|q| picked.contains(&q.id))) {
        out.push(format!("May also close this widget, which was started from {}", from.name));
    }
    if any(&|n| n.contains("vpn") || VPNS.contains(&n)) {
        out.push("May also disconnect your VPN".into());
    }
    match (any(&|n| n.starts_with("docker") || n.starts_with("com.docker")), any(&|n| WSL.contains(&n))) {
        (true, true) => out.push("Also stops Docker and WSL".into()),
        (true, false) => out.push("Also stops Docker and its containers".into()),
        (false, true) => out.push("Also stops WSL".into()),
        _ => {}
    }
    // A shell started from a shell is in the same terminal. An empty terminal window still counts as one.
    let shells = hit.iter().filter(|p| is(p, &SHELLS) && !parent(p, &map).is_some_and(|q| is(q, &SHELLS))).count();
    let n = if shells > 0 { shells } else { hit.iter().filter(|p| is(p, &TERMINALS)).count() };
    if n > 0 {
        let s = if n == 1 { "" } else { "s" };
        let themselves = hit.iter().any(|p| picked.contains(&p.id) && is(p, &SHELLS));
        out.push(if themselves { format!("Also stops anything running in {n} terminal{s}") } else { format!("Also stops {n} terminal{s}") });
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::Lister;
    use std::time::Instant;
    use Group::*;

    fn places() -> Places {
        Places::new().expect("no Windows folder")
    }

    fn win() -> String {
        places().folders[0].trim_end_matches('\\').to_owned()
    }

    /// An ordinary program at that path, with every check passed.
    fn fake(path: &str) -> Facts<'_> {
        let name = path.rsplit('\\').next().unwrap();
        Facts {
            pid: 99,
            name: name.strip_suffix(".exe").unwrap_or(name),
            place: Some(places().of(path)),
            ours: false,
            critical: Some(false),
            windows_package: Some(false),
            own_session: true,
            above: None,
            service: Some(false),
            query: Access::Allowed,
            close: Access::Allowed,
            elevated: Some(false),
            own_account: Some(true),
        }
    }

    #[test]
    fn the_20_made_up_cases() {
        let w = win();
        let (d, cmd) = (&w[..2], format!("{w}\\System32\\cmd.exe"));
        let (apps, old, explorer) = (format!("{d}\\WindowsApps\\x.exe"), format!("{d}\\Windows.old\\x.exe"), format!("{}\\EXPLORER.EXE", w.to_uppercase()));
        let (nested, a) = (format!("{w}\\System32\\fake\\cmd.exe"), format!("{d}\\Program Files\\a.exe"));
        let view = format!("{d}\\Program Files (x86)\\e\\msedgewebview2.exe");
        let cases = [
            (fake(&apps), Program),
            (fake(&old), Program),
            (fake(&explorer), Essential),
            (fake(&cmd), Program),
            (Facts { own_session: false, ..fake(&cmd) }, Essential),
            (Facts { elevated: Some(true), ..fake(&cmd) }, NeedsAdmin),
            (fake(&nested), Essential),
            (Facts { place: None, ..fake("x") }, Essential),
            (Facts { critical: Some(true), ..fake(&a) }, Essential),
            (Facts { critical: None, ..fake(&a) }, Essential),
            (Facts { elevated: None, ..fake(&a) }, Essential),
            (Facts { own_account: None, ..fake(&a) }, Essential),
            (Facts { own_account: Some(false), ..fake(&a) }, NeedsAdmin),
            (Facts { close: Access::Refused, ..fake(&a) }, NeedsAdmin),
            (Facts { query: Access::Refused, critical: None, elevated: None, own_account: None, ..fake(&a) }, NeedsAdmin),
            (Facts { service: Some(true), ..fake(&a) }, NeedsAdmin),
            (Facts { own_session: false, ..fake(&a) }, Essential),
            (fake(&a), Program),
            (fake(&view), Essential),
            (Facts { place: None, ..fake("vmmemWSL") }, NeedsAdmin),
        ];
        assert_eq!(cases.len(), 20);
        for (f, want) in cases {
            assert_eq!(rule(&f), want, "{f:?}");
        }
    }

    #[test]
    fn more_cases() {
        let d = &win()[..2];
        let (a, view) = (format!("{d}\\Program Files\\a.exe"), format!("{d}\\e\\msedgewebview2.exe"));
        let cases = [
            (Facts { ours: true, ..fake(&a) }, Essential),
            (Facts { pid: 4, ..fake(&a) }, Essential),
            (Facts { windows_package: Some(true), ..fake(&a) }, Essential),
            (Facts { windows_package: None, ..fake(&a) }, Essential),
            (Facts { service: None, ..fake(&a) }, Essential),
            (Facts { query: Access::Failed, ..fake(&a) }, Essential),
            (Facts { close: Access::Failed, ..fake(&a) }, Essential),
            (Facts { above: Some(Program), ..fake(&view) }, Program),
            (Facts { above: Some(NeedsAdmin), ..fake(&view) }, NeedsAdmin),
            (Facts { above: Some(Essential), ..fake(&view) }, Essential),
            (Facts { above: Some(Program), elevated: Some(true), ..fake(&view) }, NeedsAdmin),
            (Facts { above: Some(Program), ours: true, ..fake(&view) }, Essential),
        ];
        for (f, want) in cases {
            assert_eq!(rule(&f), want, "{f:?}");
        }
        for f in ["ProgramData\\Microsoft\\Windows Defender\\Platform\\1\\x.exe", "Program Files\\Windows Defender\\x.exe", "Program Files (x86)\\Windows Defender\\x.exe", "Program Files\\Common Files\\microsoft shared\\ink\\TabTip.exe", "$WINDOWS.~BT\\x.exe", "$Windows.~WS\\x.exe"] {
            assert_eq!(places().of(&format!("{d}\\{f}")), Place::Protected, "{f}");
        }
        for f in ["System32\\ping.exe", "System32\\wsl.exe", "System32\\svchost.exe"] {
            assert_eq!(places().of(&format!("{}\\{f}", win())), Place::Protected, "{f}");
        }
    }

    fn raw(pid: u32, parent: u32, started: i64, name: &str) -> Raw {
        Raw { id: ProcId { pid, started }, parent, name: name.into(), path: None, session: 1, cpu_time: 0, memory: 0, committed: 0, io: 0, faults: 0 }
    }

    #[test]
    fn a_webview_belongs_to_the_app_that_started_it() {
        let all = [raw(10, 1, 5, "app"), raw(20, 10, 6, WEBVIEW), raw(30, 20, 7, WEBVIEW), raw(40, 50, 7, WEBVIEW), raw(50, 1, 9, "newer"), raw(60, 60, 1, WEBVIEW), raw(70, 80, 3, WEBVIEW), raw(80, 70, 3, WEBVIEW)];
        let map = by_pid(&all);
        let hosts: Vec<_> = all.iter().map(|p| host(p, &map)).collect();
        assert_eq!(hosts, [None, Some(10), Some(10), None, None, None, None, None]);
    }

    #[test]
    fn webviews_under_this_app_are_essential() {
        let me = Lister::new().list().into_iter().find(|p| p.id.pid == std::process::id()).unwrap();
        // These PIDs aren't multiples of 4, so no real process has them.
        let all = [raw(1_000_000_001, me.id.pid, me.id.started + 1, WEBVIEW), raw(1_000_000_002, 1_000_000_001, me.id.started + 2, WEBVIEW), me];
        assert!(Judge::new().groups(&all).values().all(|g| *g == Essential));
    }

    #[test]
    fn warnings_name_what_else_stops() {
        let me = std::process::id();
        let all = [
            raw(8, 0, 1, "WindowsTerminal"), raw(12, 8, 2, "pwsh"), raw(16, 8, 2, "cmd"), raw(20, 16, 3, "powershell"), raw(me, 12, 4, "widget"),
            raw(1_000_000_001, 0, 1, "Docker Desktop"), raw(1_000_000_002, 1_000_000_001, 2, "wsl"), raw(1_000_000_003, 0, 1, "NordVPN"), raw(1_000_000_004, 0, 1, "chrome"),
        ];
        let ask = |i: &[usize]| warnings(&i.iter().map(|i| all[*i].id).collect::<Vec<_>>(), &all);
        assert_eq!(ask(&[8]), Vec::<String>::new());
        assert_eq!(ask(&[0]), ["May also close this widget, which was started from WindowsTerminal", "Also stops 2 terminals"]);
        assert_eq!(ask(&[2]), ["Also stops anything running in 1 terminal"]);
        assert_eq!(ask(&[5, 7]), ["May also disconnect your VPN", "Also stops Docker and WSL"]);
        assert_eq!(ask(&[0, 5, 7]).len(), 3);
    }

    #[test]
    #[ignore = "prints this PC's own figures"]
    fn live_counts() {
        let (mut lister, mut judge) = (Lister::new(), Judge::new());
        for turn in ["cold", "warm", "warm", "warm", "warm"] {
            let all = lister.list();
            let t = Instant::now();
            let g = judge.groups(&all);
            let took = t.elapsed();
            let n = |w| g.values().filter(|x| **x == w).count();
            println!("{turn}: {took:?}, {} processes: {} programs, {} needs admin, {} essential", all.len(), n(Program), n(NeedsAdmin), n(Essential));
            assert_eq!(g.len(), all.len());
        }
        let all = lister.list();
        let g = judge.groups(&all);
        for w in [Program, NeedsAdmin] {
            let mut names: Vec<_> = all.iter().filter(|p| g[&p.id] == w).map(|p| p.name.as_str()).collect();
            names.sort();
            names.dedup();
            println!("{w:?}: {}", names.join(", "));
        }
        let mut inside: Vec<_> = all.iter().filter(|p| g[&p.id] == Program).filter_map(|p| p.path.as_deref()).filter(|p| p.to_lowercase().starts_with(&(win() + "\\"))).collect();
        inside.sort();
        inside.dedup();
        println!("programs in the Windows folder: {inside:?}");
        println!("needs admin or essential, with no answer yet: {}", all.iter().filter(|p| !judge.known.contains_key(&p.id)).count());
    }
}
