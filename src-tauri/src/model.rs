//! The types every part shares.

use serde::Serialize;
use std::sync::Arc;

/// A PID and when it started. Windows reuses PIDs, so a PID alone doesn't say which process is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcId {
    pub pid: u32,
    /// Windows file time, in 100 ns steps.
    pub started: i64,
}

/// What Windows says about one process, before anything is worked out.
#[derive(Clone, Debug)]
pub struct Raw {
    pub id: ProcId,
    /// The PID that started it. That process may be gone, and its PID may belong to a newer one.
    pub parent: u32,
    /// File name without ".exe".
    pub name: String,
    /// Full path with a drive letter. None for Windows' own special processes.
    pub path: Option<String>,
    pub session: u32,
    /// CPU time since it started, in 100 ns steps.
    pub cpu_time: u64,
    /// Private working set, in bytes.
    pub memory: u64,
    pub committed: u64,
    /// Bytes read and written since it started.
    pub io: u64,
    /// Hard page faults since it started.
    pub faults: u32,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub raw: Raw,
    /// Share of the whole PC, 0 to 100.
    pub cpu: f32,
    /// Its busiest engine, 0 to 100. None when it isn't using the GPU.
    pub gpu: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub cpu: f32,
    /// CPU use that belongs to no listed process.
    pub other_cpu: f32,
    pub memory: u64,
    pub memory_all: u64,
    pub committed: u64,
    pub commit_limit: u64,
    /// None until the GPU counters are ready, or when there are none.
    pub gpu: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// Shared with the next reading when that one only refreshes the totals.
    pub procs: Arc<Vec<Proc>>,
    pub totals: Totals,
    /// PIDs with a visible window that has stopped responding.
    pub frozen: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Group {
    Program,
    NeedsAdmin,
    Essential,
}

/// What came of closing something. Counts of processes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Outcome {
    pub closed: u32,
    pub still_open: u32,
    /// Already gone, or the PID now belongs to another process.
    pub gone: u32,
    pub refused: u32,
    pub restarted: bool,
}
