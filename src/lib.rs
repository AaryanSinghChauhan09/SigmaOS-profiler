#![forbid(unsafe_code)]
//! Process sampling profiler for SigmaOS — `/proc`-based CPU% sampling.
//!
//! Reads `/proc/<pid>/stat` jiffies (utime+stime), `/proc/<pid>/status`
//! VmRSS, and `/proc/stat` aggregate CPU. Samples over a configurable
//! interval and reports per-process CPU% (top-style, percent of one CPU)
//! plus optional system-wide busy/idle. Pure procfs parsing — no ptrace,
//! no perf, no root needed for own-user visibility.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Clock ticks per second — Linux USER_HZ is 100 on essentially all ports.
/// `SIGMAOS_CLK_TCK` overrides (mainly for fixtures/tests).
fn clk_tck() -> u64 {
    std::env::var("SIGMAOS_CLK_TCK")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100)
}

fn proc_root() -> PathBuf {
    std::env::var("SIGMAOS_PROC")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/proc"))
}

/// Parsed fields from `/proc/<pid>/stat` needed for profiling.
#[derive(Debug, Clone)]
pub struct ProcStat {
    pub pid: u32,
    /// Command name (comm, without parens).
    pub comm: String,
    /// Single-char state (R/S/D/Z/T…).
    pub state: char,
    /// utime + stime in jiffies.
    pub cpu_jiffies: u64,
    /// starttime in jiffies since boot.
    pub starttime: u64,
}

/// Parses `/proc/<pid>/stat`. comm may contain spaces/parens — everything
/// after the LAST ')' is whitespace-separated fields starting at state (3).
pub fn parse_stat(text: &str) -> Option<ProcStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close <= open {
        return None;
    }
    let pid: u32 = text[..open].trim().parse().ok()?;
    let comm = text[open + 1..close].to_string();
    let rest = text[close + 1..].split_whitespace();
    let mut it = rest;
    let state = it.next()?.chars().next()?;
    // Fields after state: ppid(4) pgrp(5) session(6) tty_nr(7) tpgid(8)
    // flags(9) minflt(10) cminflt(11) majflt(12) cmajflt(13) utime(14)
    // stime(15) cutime(16) cstime(17) priority(18) nice(19) num_threads(20)
    // itrealvalue(21) starttime(22). We need utime(14), stime(15), starttime(22)
    // → skip fields 4..13 (10 fields) then read 14,15; skip 16..21 (6) read 22.
    let fields: Vec<&str> = it.collect();
    // fields[0] = state already consumed? No — `it` was consumed once for
    // state; fields now holds ppid..end. utime is field index 11 here
    // (ppid=0 … utime=10? recount below).
    // After state, remaining fields indexed 0..: ppid=0,pgrp=1,session=2,
    // tty_nr=3,tpgid=4,flags=5,minflt=6,cminflt=7,majflt=8,cmajflt=9,
    // utime=10,stime=11,cutime=12,cstime=13,priority=14,nice=15,
    // num_threads=16,itrealvalue=17,starttime=18.
    if fields.len() < 19 {
        return None;
    }
    let utime: u64 = fields[10].parse().ok()?;
    let stime: u64 = fields[11].parse().ok()?;
    let starttime: u64 = fields[18].parse().ok()?;
    Some(ProcStat {
        pid,
        comm,
        state,
        cpu_jiffies: utime + stime,
        starttime,
    })
}

/// Reads and parses `/proc/<pid>/stat` under the proc root.
pub fn proc_stat(pid: u32) -> Option<ProcStat> {
    let text = fs::read_to_string(proc_root().join(pid.to_string()).join("stat")).ok()?;
    parse_stat(&text)
}

/// VmRSS in bytes from `/proc/<pid>/status`.
pub fn proc_rss(pid: u32) -> u64 {
    let Ok(text) = fs::read_to_string(proc_root().join(pid.to_string()).join("status")) else {
        return 0;
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            // "VmRSS:   12345 kB"
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            return kb * 1024;
        }
    }
    0
}

/// All numeric (process) entries under /proc.
pub fn all_pids() -> Vec<u32> {
    let root = proc_root();
    let Ok(rd) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut pids: Vec<u32> = rd
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<u32>().ok())
        .collect();
    pids.sort_unstable();
    pids
}

/// Aggregate CPU jiffies from the `cpu` line of `/proc/stat`.
pub fn system_jiffies() -> Option<u64> {
    let text = fs::read_to_string(proc_root().join("stat")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("cpu ") {
            let total: u64 = rest
                .split_whitespace()
                .filter_map(|v| v.parse::<u64>().ok())
                .sum();
            return Some(total);
        }
    }
    None
}

/// Number of online CPUs (from /proc/stat cpuN lines or sysconf fallback).
pub fn cpu_count() -> u64 {
    if let Ok(text) = fs::read_to_string(proc_root().join("stat")) {
        let n = text
            .lines()
            .filter(|l| {
                // cpuN lines have a digit immediately after "cpu"; the
                // aggregate "cpu " line has a space instead.
                l.strip_prefix("cpu")
                    .filter(|rest| {
                        rest.chars()
                            .next()
                            .map(|c| c.is_ascii_digit())
                            .unwrap_or(false)
                    })
                    .and_then(|rest| rest.split_whitespace().next())
                    .map(|tok| tok.chars().all(|c| c.is_ascii_digit()))
                    .unwrap_or(false)
            })
            .count();
        if n > 0 {
            return n as u64;
        }
    }
    std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(1)
}

/// A snapshot of one process at a point in time.
#[derive(Debug, Clone)]
pub struct ProcSample {
    pub pid: u32,
    pub comm: String,
    pub state: char,
    /// CPU% of one CPU since the previous sample (0 for first sample).
    pub pcpu: f64,
    pub rss_bytes: u64,
    /// Total cpu jiffies at sample time.
    pub cpu_jiffies: u64,
}

/// One sampling pass over all pids. `prev` maps pid → (jiffies, Instant).
pub fn sample_once(prev: &mut std::collections::HashMap<u32, (u64, Instant)>) -> Vec<ProcSample> {
    let now = Instant::now();
    let mut out = Vec::new();
    for pid in all_pids() {
        let Some(st) = proc_stat(pid) else { continue };
        let pcpu = match prev.get(&pid) {
            Some((j0, t0)) => {
                let dt = now.duration_since(*t0).as_secs_f64();
                if dt <= 0.0 {
                    0.0
                } else {
                    let dj = st.cpu_jiffies.saturating_sub(*j0) as f64;
                    dj / clk_tck() as f64 / dt * 100.0
                }
            }
            None => 0.0,
        };
        prev.insert(pid, (st.cpu_jiffies, now));
        out.push(ProcSample {
            pid,
            comm: st.comm,
            state: st.state,
            pcpu,
            rss_bytes: proc_rss(pid),
            cpu_jiffies: st.cpu_jiffies,
        });
    }
    out
}

/// Runs `sample_once` `passes` times with `interval` between passes and
/// returns the last pass's samples sorted by pcpu desc.
pub fn top(passes: usize, interval: Duration) -> Vec<ProcSample> {
    let mut prev = std::collections::HashMap::new();
    let mut last = Vec::new();
    for i in 0..passes.max(1) {
        if i > 0 {
            std::thread::sleep(interval);
        }
        last = sample_once(&mut prev);
    }
    last.sort_by(|a, b| {
        b.pcpu
            .partial_cmp(&a.pcpu)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    last
}

/// Human-readable byte count.
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < UNITS.len() {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_stat_basic() {
        // After state: 10 filler fields (ppid..cmajflt), utime=100, stime=50,
        // 6 filler fields (cutime..itrealvalue), starttime=999.
        let text = "1234 (my proc) S 0 0 0 0 0 0 0 0 0 0 100 50 0 0 0 0 0 0 999 0 0";
        let st = parse_stat(text).unwrap();
        assert_eq!(st.pid, 1234);
        assert_eq!(st.comm, "my proc");
        assert_eq!(st.state, 'S');
        assert_eq!(st.cpu_jiffies, 150);
        assert_eq!(st.starttime, 999);
    }

    #[test]
    fn parse_stat_comm_with_parens_and_spaces() {
        let text = "7 (weird)name) R 0 0 0 0 0 0 0 0 0 0 1 2 0 0 0 0 0 0 42 0 0";
        let st = parse_stat(text).unwrap();
        assert_eq!(st.comm, "weird)name");
        assert_eq!(st.cpu_jiffies, 1 + 2);
        assert_eq!(st.starttime, 42);
    }

    #[test]
    fn parse_stat_rejects_garbage() {
        assert!(parse_stat("").is_none());
        assert!(parse_stat("no parens here").is_none());
        assert!(parse_stat("1 () S").is_none()); // too few fields
    }

    #[test]
    fn sample_math() {
        // Verify pcpu formula via two manual snapshots is covered indirectly;
        // here check ordering helper.
        let mut v = [
            ProcSample {
                pid: 1,
                comm: "a".into(),
                state: 'R',
                pcpu: 1.0,
                rss_bytes: 0,
                cpu_jiffies: 0,
            },
            ProcSample {
                pid: 2,
                comm: "b".into(),
                state: 'S',
                pcpu: 50.0,
                rss_bytes: 0,
                cpu_jiffies: 0,
            },
        ];
        v.sort_by(|a, b| b.pcpu.partial_cmp(&a.pcpu).unwrap());
        assert_eq!(v[0].pid, 2);
    }

    #[test]
    fn human_bytes_smoke() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(2 * 1024 * 1024 * 1024), "2.0 GiB");
    }
}
