//! Turns a reading into what the page draws.

use crate::model::{Group, Proc, ProcId, Reading};
use crate::safety;
use crate::slow::Moment;
use crate::store::Settings;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

pub const ADMIN: &str = "Needs admin";

/// The latest reading, with every process already put in its group.
#[derive(Default)]
pub struct Latest {
    pub reading: Reading,
    pub groups: Arc<HashMap<ProcId, Group>>,
    pub elevated: bool,
}

/// What the page has open, so nothing else is sent.
#[derive(Clone, Default)]
pub struct Showing {
    pub list: bool,
    pub open: HashSet<String>,
}

#[derive(Clone, Default, Serialize)]
pub struct Sums {
    pub count: u32,
    pub cpu: f32,
    pub memory: u64,
    pub gpu: Option<f32>,
}

#[derive(Clone, Serialize)]
pub struct View {
    theme: String,
    mode: String,
    opacity: u32,
    elevated: bool,
    totals: Totals,
    under: Under,
    programs: Vec<Program>,
    admin: Admin,
    essentials: Sums,
    other_cpu: f32,
    slow: Vec<Slow>,
}

#[derive(Clone, Serialize)]
struct Totals {
    cpu: f32,
    cpu_level: u8,
    memory: f32,
    memory_level: u8,
    gpu: Option<f32>,
    gpu_level: u8,
}

#[derive(Clone, Serialize)]
struct Under {
    cpu: String,
    memory: String,
    gpu: String,
}

#[derive(Clone, Serialize)]
struct Program {
    name: String,
    #[serde(flatten)]
    sums: Sums,
    frozen: bool,
    folders: Option<Vec<Folder>>,
}

#[derive(Clone, Serialize)]
struct Folder {
    folder: String,
    label: String,
    ids: Vec<Row>,
}

#[derive(Clone, Serialize)]
struct Row {
    id: String,
    pid: u32,
    cpu: f32,
    memory: u64,
    committed: u64,
    gpu: Option<f32>,
    frozen: bool,
}

#[derive(Clone, Serialize)]
struct Admin {
    #[serde(flatten)]
    sums: Sums,
    items: Option<Vec<AdminRow>>,
}

#[derive(Clone, Serialize)]
struct AdminRow {
    name: String,
    pid: u32,
    cpu: f32,
    memory: u64,
    gpu: Option<f32>,
    note: Option<&'static str>,
}

#[derive(Clone, Serialize)]
struct Slow {
    at: String,
    why: String,
    busiest: String,
}

fn sums(l: &[&Proc]) -> Sums {
    Sums {
        count: l.len() as u32,
        cpu: l.iter().map(|p| p.cpu).sum(),
        memory: l.iter().map(|p| p.raw.memory).sum(),
        gpu: l.iter().filter_map(|p| p.gpu).reduce(|a, b| a + b).map(|g| g.min(100.0)),
    }
}

fn gb(b: u64) -> String {
    format!("{:.1}", b as f64 / (1u64 << 30) as f64)
}

pub fn write_id(id: ProcId) -> String {
    format!("{}-{}", id.pid, id.started)
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |(f, _)| f)
}

/// The part of a folder that says which program it is. Many end in a name like "bin" that says nothing.
fn label(folder: &str) -> String {
    const PLAIN: [&str; 12] = ["bin", "scripts", "application", "x64", "win64", "win-x64", "release", "debug", "resources", "current", "app", "binaries"];
    let mut parts = folder.rsplit('\\');
    parts.find(|p| !PLAIN.contains(&p.to_lowercase().as_str())).unwrap_or(folder).to_owned()
}

/// Programs that can be closed, by name and then by folder. A WebView2 process counts as the app that started it.
pub fn programs(l: &Latest) -> BTreeMap<String, BTreeMap<String, Vec<&Proc>>> {
    let by_pid: HashMap<u32, &crate::model::Raw> = l.reading.procs.iter().map(|p| (p.raw.id.pid, &p.raw)).collect();
    // Names that differ only in capitals are one program.
    let mut names: HashMap<String, String> = HashMap::new();
    let mut all: BTreeMap<String, BTreeMap<String, Vec<&Proc>>> = BTreeMap::new();
    for p in l.reading.procs.iter().filter(|p| l.groups.get(&p.raw.id) == Some(&Group::Program)) {
        let owner = if p.raw.name.eq_ignore_ascii_case("msedgewebview2") { safety::host(&p.raw, &by_pid).and_then(|h| by_pid.get(&h).copied()) } else { None }.unwrap_or(&p.raw);
        let name = names.entry(owner.name.to_lowercase()).or_insert_with(|| owner.name.clone()).clone();
        let folder = folder_of(owner.path.as_deref().unwrap_or_default()).to_owned();
        all.entry(name).or_default().entry(folder).or_default().push(p);
    }
    all
}

pub fn build(l: &Latest, showing: &Showing, s: &Settings, slow: &[Moment]) -> View {
    let (r, t) = (&l.reading, &l.reading.totals);
    let level = |v: f32| (v >= s.yellow as f32) as u8 + (v >= s.red as f32) as u8;
    let frozen: HashSet<u32> = r.frozen.iter().copied().collect();
    let of = |g: Group| r.procs.iter().filter(|p| l.groups.get(&p.raw.id).copied().unwrap_or(Group::Essential) == g).collect::<Vec<_>>();
    let programs = programs(l);
    let (admin, essentials) = (of(Group::NeedsAdmin), of(Group::Essential));

    let each: Vec<(String, Sums)> = programs
        .iter()
        .map(|(n, f)| (n.clone(), sums(&f.values().flatten().copied().collect::<Vec<_>>())))
        .chain(admin.iter().map(|p| (p.raw.name.clone(), sums(&[p]))))
        .chain([("System Essentials".to_owned(), sums(&essentials))])
        .collect();
    let most = |f: &dyn Fn(&Sums) -> f64| each.iter().max_by(|a, b| f(&a.1).total_cmp(&f(&b.1))).filter(|x| f(&x.1) >= 0.05);
    let percent = |x: Option<&(String, Sums)>, f: &dyn Fn(&Sums) -> f32| x.map_or(String::new(), |(n, s)| format!("{n} {:.0}%", f(s).max(1.0)));

    let share = |a: u64, b: u64| if b == 0 { 0.0 } else { a as f32 * 100.0 / b as f32 };
    let (memory, commit) = (share(t.memory, t.memory_all), share(t.committed, t.commit_limit));
    let memory_text = if level(commit) > level(memory) {
        format!("Committed {} of {} GB", gb(t.committed), gb(t.commit_limit))
    } else {
        let top = most(&|s| s.memory as f64).map_or(String::new(), |(n, s)| format!(", {n} {} GB", gb(s.memory)));
        format!("{} of {} GB{top}", gb(t.memory), gb(t.memory_all))
    };

    let row = |p: &&Proc| Row { id: write_id(p.raw.id), pid: p.raw.id.pid, cpu: p.cpu, memory: p.raw.memory, committed: p.raw.committed, gpu: p.gpu, frozen: frozen.contains(&p.raw.id.pid) };
    let programs = if !showing.list { vec![] } else {
        programs
            .into_iter()
            .zip(&each)
            .map(|((name, folders), (_, sums))| Program {
                sums: sums.clone(),
                frozen: folders.values().flatten().any(|p| frozen.contains(&p.raw.id.pid)),
                folders: showing.open.contains(&name).then(|| folders.into_iter().map(|(folder, l)| Folder { label: label(&folder), ids: l.iter().map(row).collect(), folder }).collect()),
                name,
            })
            .collect()
    };
    let note = |p: &Proc| p.raw.name.eq_ignore_ascii_case("vmmemWSL").then_some("Memory used by WSL. Run wsl --shutdown to free it.");
    let items = (showing.list && showing.open.contains(ADMIN))
        .then(|| admin.iter().map(|p| AdminRow { name: p.raw.name.clone(), pid: p.raw.id.pid, cpu: p.cpu, memory: p.raw.memory, gpu: p.gpu, note: note(p) }).collect());
    // Closed, the page draws none of these. Leaving them out lets the app see that nothing on screen changed.
    let seen = |s: Sums| if showing.list { s } else { Sums::default() };
    View {
        theme: s.theme.clone(),
        mode: s.mode.clone(),
        opacity: s.opacity,
        elevated: l.elevated,
        totals: Totals { cpu: t.cpu.round(), cpu_level: level(t.cpu), memory: memory.round(), memory_level: level(memory.max(commit)), gpu: t.gpu.map(f32::round), gpu_level: level(t.gpu.unwrap_or(0.0)) },
        under: Under { cpu: percent(most(&|s| s.cpu as f64), &|s| s.cpu), memory: memory_text, gpu: percent(most(&|s| s.gpu.unwrap_or(0.0) as f64), &|s| s.gpu.unwrap_or(0.0)) },
        programs,
        admin: Admin { sums: seen(sums(&admin)), items },
        essentials: seen(sums(&essentials)),
        other_cpu: if showing.list { t.other_cpu } else { 0.0 },
        slow: slow.iter().rev().take(5).map(|m| Slow { at: m.at.clone(), why: m.why.clone(), busiest: m.busiest.get("cpu").map(|v| v.iter().take(3).cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default() }).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Raw;

    fn proc(pid: u32, name: &str, path: &str, cpu: f32) -> Proc {
        let raw = Raw { id: ProcId { pid, started: 1 }, parent: 0, name: name.into(), path: Some(path.into()), session: 1, cpu_time: 0, memory: 1 << 30, committed: 0, io: 0, faults: 0 };
        Proc { raw, cpu, gpu: None }
    }

    #[test]
    fn programs_group_by_name_then_folder_and_pids_go_only_to_open_ones() {
        let procs = vec![proc(8, "python", r"C:\A\bin\python.exe", 1.0), proc(12, "Python", r"C:\B\python.exe", 2.0), proc(16, "x", r"C:\C\x.exe", 9.0), proc(20, "svchost", r"C:\Windows\System32\svchost.exe", 4.0)];
        let groups = procs.iter().map(|p| (p.raw.id, if p.raw.name == "svchost" { Group::Essential } else { Group::Program })).collect::<HashMap<_, _>>().into();
        let l = Latest { reading: Reading { procs: procs.into(), ..Default::default() }, groups, elevated: false };
        let v = build(&l, &Showing { list: true, open: HashSet::from(["python".into()]) }, &Settings::default(), &[]);
        assert_eq!(v.programs.iter().map(|p| (p.name.as_str(), p.sums.count)).collect::<Vec<_>>(), [("python", 2), ("x", 1)]);
        let f = v.programs[0].folders.as_ref().unwrap();
        assert_eq!(f.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert!(v.programs[1].folders.is_none());
        assert_eq!((v.essentials.count, v.under.cpu.as_str()), (1, "x 9%"));
    }

    #[test]
    fn the_warning_levels_come_from_the_settings() {
        let mut l = Latest::default();
        l.reading.totals.cpu = 60.0;
        let at = |yellow, red| build(&l, &Showing::default(), &Settings { yellow, red, ..Default::default() }, &[]).totals.cpu_level;
        assert_eq!((at(75, 90), at(60, 90), at(50, 60)), (0, 1, 2));
    }

    #[test]
    fn a_process_with_no_group_counts_as_essential() {
        let l = Latest { reading: Reading { procs: vec![proc(8, "new", r"C:\n.exe", 0.0)].into(), ..Default::default() }, ..Default::default() };
        let v = build(&l, &Showing { list: true, ..Default::default() }, &Settings::default(), &[]);
        assert_eq!((v.programs.len(), v.essentials.count), (0, 1));
        // Closed, it isn't told what it doesn't show.
        assert_eq!(build(&l, &Showing::default(), &Settings::default(), &[]).essentials.count, 0);
    }
}
