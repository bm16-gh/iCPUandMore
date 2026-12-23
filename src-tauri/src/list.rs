//! One call that lists every process, without admin rights and without opening any of them.

use crate::model::{ProcId, Raw};
use std::collections::HashMap;
use std::ffi::c_void;
use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;

#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    bytes: u16,
    room: u16,
    at: *const u16,
}

/// SYSTEM_PROCESS_INFORMATION, 64-bit.
#[repr(C)]
#[derive(Clone, Copy)]
struct Info {
    next: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    most_threads: u32,
    cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name: Text,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    peak_virtual: usize,
    virtual_size: usize,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    pools: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
    private: usize,
    /// Reads, writes, others.
    counts: [i64; 3],
    bytes: [i64; 3],
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, out: *mut c_void, size: u32, needed: *mut u32) -> i32;
}

const PROCESSES: i32 = 5;
const IMAGE_NAME: i32 = 88;
const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;

/// Lists processes, and remembers paths so each is looked up once.
#[derive(Default)]
pub struct Lister {
    paths: HashMap<ProcId, Option<String>>,
    drives: Vec<(String, String)>,
    room: Vec<u64>,
}

impl Lister {
    pub fn new() -> Self {
        Self { drives: drives(), room: vec![0; 1 << 17], ..Default::default() }
    }

    /// Every process except Idle. Empty if Windows refuses, which it hasn't been seen to do.
    pub fn list(&mut self) -> Vec<Raw> {
        loop {
            let mut needed = 0;
            // SAFETY: `room` is that many bytes long and aligned for the structs Windows writes.
            let s = unsafe { NtQuerySystemInformation(PROCESSES, self.room.as_mut_ptr().cast(), (self.room.len() * 8) as u32, &mut needed) };
            match s {
                0 => break,
                TOO_SMALL => self.room.resize(needed as usize / 8 + (1 << 14), 0),
                _ => return vec![],
            }
        }
        let (base, mut at, mut all) = (self.room.as_ptr().cast::<u8>(), 0usize, vec![]);
        loop {
            // SAFETY: Windows filled `room` with a chain of these, and `next` leads from one to the next.
            let i = unsafe { *base.add(at).cast::<Info>() };
            if i.pid != 0 {
                let name = if i.name.at.is_null() {
                    String::new()
                } else {
                    // SAFETY: the name lies inside `room`, `bytes` long.
                    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(i.name.at, i.name.bytes as usize / 2) })
                };
                let id = ProcId { pid: i.pid as u32, started: i.created };
                all.push(Raw {
                    id,
                    parent: i.parent as u32,
                    name: name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(&name).to_owned(),
                    path: None,
                    session: i.session,
                    cpu_time: (i.user + i.kernel) as u64,
                    memory: i.private_working_set as u64,
                    committed: i.private as u64,
                    io: (i.bytes[0] + i.bytes[1]) as u64,
                    faults: i.hard_faults,
                });
            }
            if i.next == 0 {
                break;
            }
            at += i.next as usize;
        }
        for p in &mut all {
            let drives = &mut self.drives;
            p.path = self
                .paths
                .entry(p.id)
                .or_insert_with(|| {
                    let full = path(p.id.pid)?;
                    lettered(&full, drives).or_else(|| {
                        // A drive may have been plugged in or unlocked since.
                        *drives = self::drives();
                        lettered(&full, drives)
                    })
                })
                .clone();
        }
        if self.paths.len() > all.len() * 2 {
            let now: std::collections::HashSet<_> = all.iter().map(|p| p.id).collect();
            self.paths.retain(|id, _| now.contains(id));
        }
        all
    }
}

/// Windows' own names for the drives, such as "\Device\HarddiskVolume6" for "C:".
fn drives() -> Vec<(String, String)> {
    ('A'..='Z')
        .filter_map(|d| {
            let (name, mut out) = ([d as u16, b':' as u16, 0], [0u16; 512]);
            // SAFETY: `name` ends in a zero and `out` is as long as stated.
            let n = unsafe { QueryDosDeviceW(name.as_ptr(), out.as_mut_ptr(), out.len() as u32) };
            let end = out.iter().position(|c| *c == 0)?;
            (n > 0).then(|| (String::from_utf16_lossy(&out[..end]) + "\\", format!("{d}:\\")))
        })
        .collect()
}

/// Where the program is, under Windows' own name for the drive.
fn path(pid: u32) -> Option<String> {
    #[repr(C)]
    struct Ask {
        pid: usize,
        name: Text,
    }
    let mut out = vec![0u16; 32767];
    let mut ask = Ask { pid: pid as usize, name: Text { bytes: 0, room: 65534, at: out.as_mut_ptr() } };
    // SAFETY: `ask` points at `out`, which is as long as it says. Windows writes only to those two.
    let s = unsafe { NtQuerySystemInformation(IMAGE_NAME, (&mut ask as *mut Ask).cast(), std::mem::size_of::<Ask>() as u32, std::ptr::null_mut()) };
    if s != 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&out[..ask.name.bytes as usize / 2]))
}

fn lettered(full: &str, drives: &[(String, String)]) -> Option<String> {
    drives.iter().find_map(|(device, letter)| full.strip_prefix(device.as_str()).map(|rest| format!("{letter}{rest}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_is_in_the_list_with_its_path() {
        let all = Lister::new().list();
        let me = all.iter().find(|p| p.id.pid == std::process::id()).expect("not listed");
        assert_eq!(me.path.as_deref().map(str::to_lowercase), std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase()));
        assert!(me.memory > 0 && me.committed > 0 && me.id.started > 0);
        assert!(all.len() > 50 && all.iter().filter(|p| p.path.is_none()).count() < 12);
    }

    #[test]
    fn a_drive_that_appeared_later_is_found() {
        let mut l = Lister::new();
        l.drives.clear();
        let all = l.list();
        assert!(all.iter().any(|p| p.id.pid == std::process::id() && p.path.is_some()));
    }
}
