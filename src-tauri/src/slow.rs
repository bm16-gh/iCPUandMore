//! Decides what a slow moment is, and says what was busy at the time.

use crate::model::{Proc, ProcId, Reading};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CPU_HIGH: f32 = 90.0;
const CPU_FOR: Duration = Duration::from_secs(10);
const COMMIT_HIGH: f64 = 0.90;
const COMMIT_AGAIN: Duration = Duration::from_secs(600);
pub const KEEP: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Local date and time.
    pub at: String,
    pub why: String,
    /// The five programs using the most, for each figure.
    pub busiest: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
pub struct Watch {
    cpu_since: Option<Instant>,
    cpu_noted: bool,
    commit_above: bool,
    commit_noted: Option<Instant>,
    frozen: HashSet<u32>,
    before: HashMap<ProcId, (u64, u32)>,
    /// Input, output and page faults between the last two full readings.
    since: HashMap<ProcId, (u64, u32)>,
    seen: Arc<Vec<Proc>>,
}

impl Watch {
    /// What's wrong in this reading that wasn't already noted.
    pub fn check(&mut self, r: &Reading, now: Instant) -> Vec<Moment> {
        let mut why = vec![];
        if !Arc::ptr_eq(&self.seen, &r.procs) {
            self.since = r.procs.iter().filter_map(|p| self.before.get(&p.raw.id).map(|b| (p.raw.id, (p.raw.io.saturating_sub(b.0), p.raw.faults.saturating_sub(b.1))))).collect();
            self.before = r.procs.iter().map(|p| (p.raw.id, (p.raw.io, p.raw.faults))).collect();
            self.seen = r.procs.clone();
        }
        if r.totals.cpu > CPU_HIGH {
            let since = *self.cpu_since.get_or_insert(now);
            if !self.cpu_noted && now.duration_since(since) >= CPU_FOR {
                self.cpu_noted = true;
                why.push(format!("CPU over {CPU_HIGH:.0}% for 10 seconds"));
            }
        } else {
            (self.cpu_since, self.cpu_noted) = (None, false);
        }
        let above = r.totals.commit_limit > 0 && r.totals.committed as f64 > r.totals.commit_limit as f64 * COMMIT_HIGH;
        if above && !self.commit_above && self.commit_noted.is_none_or(|t| now.duration_since(t) >= COMMIT_AGAIN) {
            self.commit_noted = Some(now);
            why.push(format!("Committed memory at {:.0}% of its limit", r.totals.committed as f64 * 100.0 / r.totals.commit_limit as f64));
        }
        self.commit_above = above;
        let frozen: HashSet<u32> = r.frozen.iter().copied().collect();
        for pid in frozen.difference(&self.frozen) {
            let name = r.procs.iter().find(|p| p.raw.id.pid == *pid).map_or("A program", |p| p.raw.name.as_str());
            why.push(format!("{name} stopped responding"));
        }
        self.frozen = frozen;
        let busiest = if why.is_empty() { BTreeMap::new() } else { self.busiest(r) };
        why.into_iter().map(|why| Moment { at: stamp(), why, busiest: busiest.clone() }).collect()
    }

    fn busiest(&self, r: &Reading) -> BTreeMap<String, Vec<String>> {
        let since = |p: &Proc| self.since.get(&p.raw.id).copied().unwrap_or_default();
        let mb = |b: f64| format!("{:.0} MB", b / 1048576.0);
        BTreeMap::from([
            ("cpu".into(), top(r, |p| p.cpu as f64, |v| format!("{v:.1}%"))),
            ("memory".into(), top(r, |p| p.raw.committed as f64, mb)),
            ("gpu".into(), top(r, |p| p.gpu.unwrap_or(0.0) as f64, |v| format!("{v:.1}%"))),
            ("input and output".into(), top(r, |p| since(p).0 as f64, mb)),
            ("page faults".into(), top(r, |p| since(p).1 as f64, |v| format!("{v:.0}"))),
        ])
    }
}

/// The five names with the highest totals.
fn top(r: &Reading, figure: impl Fn(&Proc) -> f64, write: impl Fn(f64) -> String) -> Vec<String> {
    let mut sums: HashMap<&str, f64> = HashMap::new();
    for p in r.procs.iter() {
        *sums.entry(&p.raw.name).or_default() += figure(p);
    }
    let mut all: Vec<_> = sums.into_iter().filter(|(_, v)| *v >= 0.05).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.into_iter().take(5).map(|(n, v)| format!("{n} {}", write(v))).collect()
}

pub fn stamp() -> String {
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: Windows writes the time into `t` and nothing else.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Raw, Totals};

    fn reading(cpu: f32, committed: u64, frozen: &[u32]) -> Reading {
        let raw = Raw { id: ProcId { pid: 7, started: 1 }, parent: 0, name: "busy".into(), path: None, session: 1, cpu_time: 0, memory: 0, committed: 5 << 20, io: 0, faults: 0 };
        Reading { procs: vec![Proc { raw, cpu, gpu: None }].into(), totals: Totals { cpu, committed, commit_limit: 100, ..Default::default() }, frozen: frozen.to_vec() }
    }

    #[test]
    fn each_kind_is_noted_once_until_it_ends() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let s = Duration::from_secs;
        assert!(w.check(&reading(95.0, 10, &[]), t).is_empty());
        let m = w.check(&reading(95.0, 10, &[]), t + s(10));
        assert_eq!((m.len(), m[0].busiest["cpu"][0].as_str()), (1, "busy 95.0%"));
        assert!(w.check(&reading(95.0, 10, &[]), t + s(20)).is_empty());
        assert_eq!(w.check(&reading(5.0, 95, &[7]), t + s(22)).len(), 2);
        assert!(w.check(&reading(5.0, 95, &[7]), t + s(24)).is_empty());
        // Dropping below and coming straight back isn't worth a second entry.
        assert!(w.check(&reading(5.0, 10, &[]), t + s(26)).is_empty());
        assert!(w.check(&reading(5.0, 95, &[]), t + s(28)).is_empty());
        assert_eq!(w.check(&reading(5.0, 10, &[7]), t + s(30))[0].why, "busy stopped responding");
    }

    #[test]
    fn a_reading_that_only_refreshes_the_totals_keeps_what_each_program_read_and_wrote() {
        let (mut w, t) = (Watch::default(), Instant::now());
        let with = |io: u64| {
            let mut r = reading(5.0, 10, &[]);
            Arc::make_mut(&mut r.procs)[0].raw.io = io << 20;
            r
        };
        w.check(&with(10), t);
        let r = with(40);
        w.check(&r, t);
        let later = Reading { procs: r.procs.clone(), ..reading(5.0, 95, &[]) };
        assert_eq!(w.check(&later, t)[0].busiest["input and output"], ["busy 30 MB"]);
    }

    #[test]
    fn a_stamp_reads_like_2026_01_02_03_04_05() {
        let s = stamp();
        assert_eq!(s.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>(), "0000-00-00 00:00:00");
        assert!(s.as_str() > "2026-01-01");
    }
}
