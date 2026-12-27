//! Integration tests for sigmaos-profiler — fixture /proc tree.

use sigmaos_profiler_lib as prof;
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
}
impl EnvGuard {
    fn set(vars: &[(&'static str, &str)]) -> Self {
        let saved = vars
            .iter()
            .map(|(k, _)| (*k, std::env::var(k).ok()))
            .collect();
        for (k, v) in vars {
            std::env::set_var(k, v);
        }
        EnvGuard { saved }
    }
}
impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }
}

/// Builds a fixture proc root: proc/{pid}/stat + status, proc/stat.
fn fixture_proc() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    // pid 100: utime=100 stime=50 → cpu_jiffies 150
    let p100 = dir.path().join("100");
    fs::create_dir_all(&p100).unwrap();
    fs::write(
        p100.join("stat"),
        "100 (worker) R 1 2 3 4 5 6 7 8 9 10 100 50 0 0 0 0 0 0 999 0 0",
    )
    .unwrap();
    fs::write(p100.join("status"), "Name:\tworker\nVmRSS:\t   2048 kB\n").unwrap();
    // pid 200: utime=10 stime=5 → 15
    let p200 = dir.path().join("200");
    fs::create_dir_all(&p200).unwrap();
    fs::write(
        p200.join("stat"),
        "200 (idle) S 1 2 3 4 5 6 7 8 9 10 10 5 0 0 0 0 0 0 888 0 0",
    )
    .unwrap();
    fs::write(p200.join("status"), "Name:\tidle\nVmRSS:\t    512 kB\n").unwrap();
    // proc/stat aggregate
    fs::write(
        dir.path().join("stat"),
        "cpu  100 0 50 1000 0 0 0 0 0 0\ncpu0 50 0 25 500 0 0 0 0 0 0\ncpu1 50 0 25 500 0 0 0 0 0 0\nintr 0\n",
    )
    .unwrap();
    dir
}

#[test]
fn parses_fixture_processes() {
    let _g = ENV_LOCK.lock().unwrap();
    let proc = fixture_proc();
    let _env = EnvGuard::set(&[("SIGMAOS_PROC", proc.path().to_str().unwrap())]);
    let pids = prof::all_pids();
    assert_eq!(
        pids,
        vec![100, 200],
        "pids={pids:?} proc={}",
        proc.path().display()
    );
    let st = prof::proc_stat(100).unwrap();
    assert_eq!(st.comm, "worker");
    assert_eq!(st.state, 'R');
    assert_eq!(st.cpu_jiffies, 150);
    assert_eq!(prof::proc_rss(100), 2048 * 1024);
    assert_eq!(prof::proc_rss(200), 512 * 1024);
    assert_eq!(prof::system_jiffies(), Some(1150));
    assert_eq!(prof::cpu_count(), 2);
}

#[test]
fn sample_once_reports_zero_first_pass() {
    let _g = ENV_LOCK.lock().unwrap();
    let proc = fixture_proc();
    let _env = EnvGuard::set(&[("SIGMAOS_PROC", proc.path().to_str().unwrap())]);
    let mut prev = std::collections::HashMap::new();
    let samples = prof::sample_once(&mut prev);
    assert_eq!(samples.len(), 2);
    assert!(samples.iter().all(|s| s.pcpu == 0.0));
}

#[test]
fn pcpu_grows_with_jiffies() {
    let _g = ENV_LOCK.lock().unwrap();
    let proc = fixture_proc();
    let _env = EnvGuard::set(&[("SIGMAOS_PROC", proc.path().to_str().unwrap())]);
    let mut prev = std::collections::HashMap::new();
    prof::sample_once(&mut prev);
    // Bump pid 100's jiffies by 100 (1 second of CPU at 100Hz).
    std::thread::sleep(Duration::from_millis(20));
    fs::write(
        proc.path().join("100/stat"),
        "100 (worker) R 1 2 3 4 5 6 7 8 9 10 200 50 0 0 0 0 0 0 999 0 0",
    )
    .unwrap();
    let samples = prof::sample_once(&mut prev);
    let w = samples.iter().find(|s| s.pid == 100).unwrap();
    // dj=100 jiffies over ~20ms → huge pcpu (>100% possible, one-CPU units)
    assert!(w.pcpu > 0.0, "expected positive pcpu, got {}", w.pcpu);
    let idle = samples.iter().find(|s| s.pid == 200).unwrap();
    assert_eq!(idle.pcpu, 0.0);
}

#[test]
fn top_sorts_by_pcpu() {
    let mut v = [
        prof::ProcSample {
            pid: 1,
            comm: "a".into(),
            state: 'S',
            pcpu: 2.0,
            rss_bytes: 0,
            cpu_jiffies: 0,
        },
        prof::ProcSample {
            pid: 2,
            comm: "b".into(),
            state: 'R',
            pcpu: 90.0,
            rss_bytes: 0,
            cpu_jiffies: 0,
        },
    ];
    v.sort_by(|a, b| b.pcpu.partial_cmp(&a.pcpu).unwrap());
    assert_eq!(v[0].pid, 2);
}

#[test]
fn missing_proc_returns_empty() {
    let _g = ENV_LOCK.lock().unwrap();
    let _env = EnvGuard::set(&[("SIGMAOS_PROC", "/nonexistent-proc-xyz")]);
    assert!(prof::all_pids().is_empty());
    assert!(prof::system_jiffies().is_none());
    assert_eq!(
        prof::cpu_count(),
        std::thread::available_parallelism()
            .map(|n| n.get() as u64)
            .unwrap_or(1)
    );
    let mut prev = std::collections::HashMap::new();
    assert!(prof::sample_once(&mut prev).is_empty());
}
