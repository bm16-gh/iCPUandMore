//! The threads and the app's state.
//!
//! The reader takes a reading and publishes it. The clock does nothing but notice when it woke late. The saver writes
//! files. Each close runs on a thread of its own. The lock is only held to swap or copy something.

#[cfg(test)]
use crate::model::Group;
use crate::model::{Outcome, ProcId};
use crate::sample::Sampler;
use crate::slow::{self, Moment, Watch};
use crate::store::{self, Corner, Settings};
use crate::view::{self, Latest, Showing, View};
use crate::{close, safety, startup, windows};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const EVERY: Duration = Duration::from_secs(2);
/// While the widget is hidden.
const EVERY_HIDDEN: Duration = Duration::from_secs(10);
/// How old the list of processes may get while nobody can see it. Listing them is most of what this app costs.
const LIST_CLOSED: Duration = Duration::from_secs(6);
const LIST_HIDDEN: Duration = Duration::from_secs(30);
const LATE: f64 = 3.0;
/// The page gives up on a question after 10 seconds. This is for one it forgot.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

pub struct App {
    core: Mutex<Core>,
    wake: mpsc::Sender<()>,
}

pub struct Core {
    pub settings: Settings,
    pub unsaved: bool,
    /// The last try at saving failed. Settings says so, and it's tried again every 2 seconds.
    save_failed: bool,
    pub hidden: bool,
    /// The page's window is being made, or exists.
    pub page: bool,
    /// Where the user put the widget. Opening it near an edge moves it for a while.
    pub home: Option<(i32, i32)>,
    /// The last spot the app itself chose.
    pub placed: Option<(i32, i32)>,
    /// How big the page last said it is, before the size setting.
    pub fitted: Option<(f64, f64)>,
    /// Click thru: whether something is watching for Ctrl, and whether the mouse passes through the widget right now.
    pub watching: bool,
    pub through: bool,
    /// The mouse brought it forward from behind other windows.
    pub peeking: bool,
    /// For a widget pinned to a corner: the part of the screen it was fitted to, and where that put it.
    pub settled: Option<windows::Settled>,
    /// The user asked for new figures, so the list of processes is read too.
    fresh: bool,
    pub question: Option<Question>,
    latest: Arc<Latest>,
    showing: Showing,
    slow: Vec<Moment>,
    slow_unsaved: bool,
    next_token: u64,
    /// What the page was last sent, so the same thing isn't sent again.
    sent: String,
}

/// What a close would close. The page only ever gets the token.
pub struct Question {
    token: u64,
    asked: Instant,
    name: String,
    targets: Vec<ProcId>,
    force: bool,
}

#[derive(Serialize)]
pub struct Asked {
    token: u64,
    title: String,
    warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct Answer {
    message: String,
    still_open: bool,
}

pub fn core(app: &AppHandle) -> MutexGuard<'_, Core> {
    app.state::<App>().inner().core.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn start(app: &AppHandle) {
    let (wake, woken) = mpsc::channel();
    let settings = store::load::<Settings>("settings.json").tidy();
    startup::restore(settings.start_with_windows);
    app.manage(App {
        wake,
        core: Mutex::new(Core {
            settings,
            unsaved: false,
            save_failed: false,
            hidden: false,
            page: true,
            home: None,
            placed: None,
            fitted: None,
            watching: false,
            through: false,
            peeking: false,
            settled: None,
            fresh: false,
            question: None,
            latest: Arc::default(),
            showing: Showing::default(),
            slow: store::load("slow-moments.json"),
            slow_unsaved: false,
            next_token: 1,
            sent: String::new(),
        }),
    });
    let a = app.clone();
    std::thread::spawn(move || read(&a, &woken));
    let a = app.clone();
    std::thread::spawn(move || clock(&a));
    let a = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        save(&a);
    });
}

/// A new page starts with its list closed and nothing drawn.
pub fn new_page(app: &AppHandle) -> Settings {
    let mut c = core(app);
    (c.showing, c.sent, c.fitted) = (Showing::default(), String::new(), None);
    (c.through, c.peeking) = (false, false); // a new window takes the mouse
    c.settings.clone()
}

/// Take a reading now instead of at the next turn.
pub fn wake(app: &AppHandle) {
    let _ = app.state::<App>().wake.send(());
}

pub fn refresh(app: &AppHandle) {
    core(app).fresh = true;
    wake(app);
}

fn read(app: &AppHandle, woken: &mpsc::Receiver<()>) {
    let (mut sampler, mut judge, mut watch) = (Sampler::new(), safety::Judge::new(), Watch::default());
    let elevated = safety::elevated();
    let (mut listed, mut groups, mut hidden_since) = (None::<Instant>, Arc::default(), None::<Instant>);
    loop {
        let began = Instant::now();
        let (hidden, list, fresh) = {
            let mut c = core(app);
            (c.hidden, c.showing.list, std::mem::take(&mut c.fresh))
        };
        // Turns come a few milliseconds early or late.
        let old = Duration::from_millis(200) + listed.map_or(Duration::MAX / 2, |t| t.elapsed());
        let reading = if old >= if hidden && !fresh { LIST_HIDDEN } else if list || fresh { Duration::ZERO } else { LIST_CLOSED } {
            listed = Some(began);
            let reading = sampler.read();
            let raws: Vec<_> = reading.procs.iter().map(|p| p.raw.clone()).collect();
            groups = Arc::new(judge.groups(&raws));
            reading
        } else {
            sampler.glance()
        };
        let moments = watch.check(&reading, began);
        let hidden = {
            let mut c = core(app);
            c.latest = Arc::new(Latest { reading, groups: groups.clone(), elevated });
            note(&mut c, moments);
            c.hidden
        };
        if !hidden {
            hidden_since = None;
            send(app);
            windows::follow(app);
        } else if hidden_since.get_or_insert(began).elapsed() >= crate::windows::KEEP_HIDDEN {
            crate::windows::drop_page(app);
        }
        let rest = if hidden { EVERY_HIDDEN } else { EVERY }.saturating_sub(began.elapsed());
        if let Err(mpsc::RecvTimeoutError::Disconnected) = woken.recv_timeout(rest) {
            return;
        }
        while woken.try_recv().is_ok() {}
    }
}

fn note(c: &mut Core, moments: Vec<Moment>) {
    if moments.is_empty() {
        return;
    }
    c.slow.extend(moments);
    let extra = c.slow.len().saturating_sub(slow::KEEP);
    c.slow.drain(..extra);
    c.slow_unsaved = true;
}

/// Seconds the PC has been running, not counting sleep.
fn awake() -> f64 {
    let mut t = 0;
    // SAFETY: writes one number to `t`.
    unsafe { windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime(&mut t) };
    t as f64 / 1e7
}

fn clock(app: &AppHandle) {
    const NAP: f64 = 0.5;
    loop {
        let before = awake();
        std::thread::sleep(Duration::from_secs_f64(NAP));
        let late = awake() - before - NAP;
        if late > LATE {
            let mut c = core(app);
            note(&mut c, vec![Moment { at: slow::stamp(), why: format!("This widget was held up for {late:.0} seconds"), busiest: BTreeMap::new() }]);
        }
    }
}

pub fn save(app: &AppHandle) {
    let (settings, moments) = {
        let mut c = core(app);
        let (a, b) = (std::mem::take(&mut c.unsaved), std::mem::take(&mut c.slow_unsaved));
        (a.then(|| c.settings.clone()), b.then(|| c.slow.clone()))
    };
    if settings.is_none() && moments.is_none() {
        return;
    }
    let settings = settings.is_some_and(|s| store::save("settings.json", &s).is_err());
    let moments = moments.is_some_and(|m| store::save("slow-moments.json", &m).is_err());
    let changed = {
        let mut c = core(app);
        c.unsaved |= settings;
        c.slow_unsaved |= moments;
        std::mem::replace(&mut c.save_failed, settings || moments) != (settings || moments)
    };
    if changed {
        let _ = app.emit("settings", shown(app));
    }
}

pub fn current_view(app: &AppHandle) -> View {
    let (latest, showing, settings, slow) = {
        let c = core(app);
        (c.latest.clone(), c.showing.clone(), c.settings.clone(), c.slow.iter().rev().take(5).rev().cloned().collect::<Vec<_>>())
    };
    view::build(&latest, &showing, &settings, &slow)
}

fn send(app: &AppHandle) {
    let Ok(v) = serde_json::to_string(&current_view(app)) else { return };
    {
        let mut c = core(app);
        if c.sent == v {
            return;
        }
        c.sent.clone_from(&v);
    }
    let _ = app.emit_str("view", v);
}

/// What the settings window shows.
#[derive(Clone, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    settings: Settings,
    version: &'static str,
    slow: Vec<Moment>,
    save_failed: bool,
}

pub fn shown(app: &AppHandle) -> Shown {
    let c = core(app);
    // Task Manager can switch startup off too, so ask Windows rather than the file.
    let settings = Settings { start_with_windows: startup::on(), ..c.settings.clone() };
    Shown { settings, save_failed: c.save_failed, version: env!("CARGO_PKG_VERSION"), slow: c.slow.iter().rev().cloned().collect() }
}

pub fn change(app: &AppHandle, change: serde_json::Value) -> Result<(), String> {
    let old = core(app).settings.clone();
    let mut s = serde_json::to_value(&old).unwrap_or_default();
    if let (Some(s), Some(new)) = (s.as_object_mut(), change.as_object()) {
        s.extend(new.clone());
    }
    let new = serde_json::from_value::<Settings>(s).map_err(|e| e.to_string())?;
    // Only when it's what was asked for. The user may have switched it off in Task Manager.
    if change.get("start_with_windows").is_some() {
        startup::set(new.start_with_windows)?;
    }
    {
        let mut c = core(app);
        if c.settings.corner != Corner::Free && new.corner == Corner::Free {
            // It stays where it is until it's dragged.
            c.home = c.placed.or(c.home);
            c.settings.position = c.home;
        }
        // It may have been dragged since.
        c.settings = Settings { position: c.settings.position, ..new.tidy() };
        c.unsaved = true;
    }
    windows::apply(app);
    send(app);
    let _ = app.emit("settings", shown(app));
    Ok(())
}

/// Every setting back to how it started. The widget stays where it is, and slow moments are kept.
pub fn reset(app: &AppHandle) -> Result<(), String> {
    change(app, serde_json::to_value(Settings::default()).unwrap_or_default())
}

pub fn clear_slow(app: &AppHandle) {
    {
        let mut c = core(app);
        c.slow.clear();
        c.slow_unsaved = true;
    }
    send(app);
}

pub fn showing(app: &AppHandle, list: bool, open: HashSet<String>) {
    let opened = {
        let mut c = core(app);
        let opened = list && !c.showing.list;
        c.showing = Showing { list, open };
        opened
    };
    // The page asks for the view straight after this. The figures behind it may be a few seconds old.
    if opened {
        wake(app);
    }
}

/// Work out exactly what would close, and remember it.
pub fn question(app: &AppHandle, name: String, folder: Option<String>, id: Option<String>, force: bool) -> Result<Asked, String> {
    let latest = core(app).latest.clone();
    if latest.elevated {
        return Err("Closing is off while this widget runs as administrator.".into());
    }
    let all = view::programs(&latest);
    let targets: Vec<ProcId> = all
        .get(&name)
        .into_iter()
        .flatten()
        .filter(|(f, _)| folder.as_ref().is_none_or(|want| want == *f))
        .flat_map(|(_, l)| l.iter().map(|p| p.raw.id))
        .filter(|i| id.as_ref().is_none_or(|want| *want == view::write_id(*i)))
        .collect();
    if targets.is_empty() {
        return Err(format!("{name} has already closed."));
    }
    let raws: Vec<_> = latest.reading.procs.iter().map(|p| p.raw.clone()).collect();
    let warnings = safety::warnings(&targets, &raws);
    let verb = if force { "Force close" } else { "Close" };
    let title = match targets[..] {
        [one] => format!("{verb} {name}, PID {}?", one.pid),
        _ => format!("{verb} all {} {name} PIDs?", targets.len()),
    };
    let mut c = core(app);
    let token = c.next_token;
    c.next_token += 1;
    c.question = Some(Question { token, asked: Instant::now(), name, targets, force });
    Ok(Asked { token, title, warnings })
}

/// Each question can be answered once.
pub fn answer(app: &AppHandle, token: u64) -> Result<Answer, String> {
    let q = core(app).question.take().filter(|q| q.token == token && q.asked.elapsed() < ANSWER_WITHIN).ok_or("That question ran out. Try again.")?;
    let o = close::close(&q.targets, q.force);
    wake(app);
    Ok(Answer { still_open: o.still_open > 0, message: say(&q.name, &o) })
}

fn say(name: &str, o: &Outcome) -> String {
    let pids = |n: u32| if n == 1 { "1 PID".to_owned() } else { format!("{n} PIDs") };
    let mut said = vec![];
    if o.closed > 0 {
        said.push(format!("Closed {name}, {}.", pids(o.closed)));
    } else if o.gone > 0 && o.refused + o.still_open == 0 {
        said.push(format!("{name} had already closed."));
    }
    if o.still_open > 0 {
        said.push(format!("{name} is still running. It may be asking you to save."));
    }
    if o.refused > 0 {
        said.push(format!("{} couldn’t be closed safely.", pids(o.refused)));
    }
    if o.restarted {
        said.push("It restarted.".into());
    }
    said.join(" ")
}

/// Whether anything outside Programs could be asked about. Used by the tests.
#[cfg(test)]
pub fn only_programs(l: &Latest) -> bool {
    view::programs(l).values().flat_map(|f| f.values()).flatten().all(|p| l.groups.get(&p.raw.id) == Some(&Group::Program))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one turn of the reader costs. Run in release with --ignored --nocapture.
    #[test]
    #[ignore = "prints this PC's own figures"]
    fn cost_of_a_turn() {
        let used = || {
            let mut t = [windows_sys::Win32::Foundation::FILETIME::default(); 4];
            let [a, b, k, u] = &mut t;
            // SAFETY: this handle stands for the calling thread, and Windows writes only to the four times.
            unsafe { windows_sys::Win32::System::Threading::GetThreadTimes(windows_sys::Win32::System::Threading::GetCurrentThread(), a, b, k, u) };
            (t[2].dwLowDateTime as u64 + t[3].dwLowDateTime as u64) as f64 / 1e4
        };
        let (mut sampler, mut judge, mut watch, mut spent, mut from) = (Sampler::new(), safety::Judge::new(), Watch::default(), [0.0; 4], 0.0);
        const TURNS: usize = 60;
        for turn in 0..TURNS + 4 {
            if turn == 4 {
                (spent, from) = ([0.0; 4], used());
            }
            let mut last = used();
            let mut lap = |i: usize| {
                let now = used();
                spent[i] += now - last;
                last = now;
            };
            let reading = sampler.read();
            lap(0);
            let raws: Vec<_> = reading.procs.iter().map(|p| p.raw.clone()).collect();
            let groups = judge.groups(&raws);
            lap(1);
            watch.check(&reading, Instant::now());
            let l = Latest { reading, groups: groups.into(), elevated: false };
            lap(2);
            let v = view::build(&l, &Showing::default(), &Settings::default(), &[]);
            serde_json::to_string(&v).unwrap();
            lap(3);
            std::thread::sleep(Duration::from_millis(400));
        }
        let n = TURNS as f64;
        println!("ms of CPU each turn: read {:.2}, groups {:.2}, watch {:.2}, view {:.2}, all {:.2}", spent[0] / n, spent[1] / n, spent[2] / n, spent[3] / n, (used() - from) / n);
    }

    #[test]
    fn what_happened_is_said_plainly() {
        assert_eq!(say("a", &Outcome { closed: 1, ..Default::default() }), "Closed a, 1 PID.");
        assert_eq!(say("a", &Outcome { closed: 2, restarted: true, ..Default::default() }), "Closed a, 2 PIDs. It restarted.");
        assert_eq!(say("a", &Outcome { gone: 1, ..Default::default() }), "a had already closed.");
        assert_eq!(say("a", &Outcome { still_open: 1, ..Default::default() }), "a is still running. It may be asking you to save.");
    }

    #[test]
    fn nothing_running_now_can_be_asked_about_unless_its_a_program() {
        let reading = Sampler::new().read();
        let raws: Vec<_> = reading.procs.iter().map(|p| p.raw.clone()).collect();
        let l = Latest { groups: safety::Judge::new().groups(&raws).into(), reading, elevated: false };
        assert!(only_programs(&l));
        let asked: Vec<String> = view::programs(&l).into_keys().map(|n| n.to_lowercase()).collect();
        for n in ["explorer", "svchost", "csrss", "lsass", "winlogon", "dwm", "sihost", "ctfmon", "services", "wininit", "smss", "conhost", "msmpeng"] {
            assert!(!asked.contains(&n.to_owned()), "{n}");
        }
    }
}
