#![forbid(unsafe_code)]
//! sigmaos-profiler — /proc sampling profiler CLI.
//!
//! commands:
//!   top [--interval MS] [--duration S] [--pid N] [--json] [--once]
//!                                 sample processes, print CPU% table
//!   proc <pid>                   single-process detail snapshot
//!   cpus                         online CPU count + clk_tck
//!   status                       procfs diagnostics
//!   doctor                       environment check

use sigmaos_profiler_lib as prof;
use std::time::Duration;

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-profiler <command>\n\
         \n\
         commands:\n\
         \x20 top [--interval MS] [--duration S] [--pid N] [--json] [--once]\n\
         \x20     --interval MS   sample interval in ms (default 1000)\n\
         \x20     --duration S    seconds to sample (default 1; --once = single pass)\n\
         \x20     --pid N         only track this pid\n\
         \x20     --json          JSON output\n\
         \x20 proc <pid>          detail for one process\n\
         \x20 cpus                 CPU count and clock tick\n\
         \x20 status               procfs diagnostics\n\
         \x20 doctor               environment check"
    );
    std::process::exit(2);
}

struct TopOpts {
    interval_ms: u64,
    duration_s: u64,
    pid: Option<u32>,
    json: bool,
    once: bool,
}

fn parse_top(args: &[String]) -> TopOpts {
    let mut o = TopOpts {
        interval_ms: 1000,
        duration_s: 1,
        pid: None,
        json: false,
        once: false,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--interval" => {
                i += 1;
                o.interval_ms = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(1000);
            }
            "--duration" => {
                i += 1;
                o.duration_s = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(1);
            }
            "--pid" => {
                i += 1;
                o.pid = args.get(i).and_then(|v| v.parse().ok());
            }
            "--json" => o.json = true,
            "--once" => o.once = true,
            other => {
                eprintln!("sigmaos-profiler: unknown option '{other}'");
                usage();
            }
        }
        i += 1;
    }
    o
}

fn cmd_top(args: &[String]) -> i32 {
    let o = parse_top(args);
    let passes = if o.once {
        2 // need two samples for nonzero pcpu
    } else {
        ((o.duration_s * 1000) / o.interval_ms.max(1)).max(2) as usize
    };
    let mut samples = prof::top(passes, Duration::from_millis(o.interval_ms));
    if let Some(pid) = o.pid {
        samples.retain(|s| s.pid == pid);
    }
    if o.json {
        println!("[");
        for (i, s) in samples.iter().enumerate() {
            let comma = if i + 1 < samples.len() { "," } else { "" };
            println!(
                "  {{\"pid\":{},\"comm\":\"{}\",\"state\":\"{}\",\"pcpu\":{:.2},\"rss_bytes\":{}}}{}",
                s.pid,
                s.comm.replace('"', "'"),
                s.state,
                s.pcpu,
                s.rss_bytes,
                comma
            );
        }
        println!("]");
        return 0;
    }
    println!(
        "{:>7} {:<6} {:>6} {:>10} COMMAND",
        "PID", "STATE", "%CPU", "RSS"
    );
    for s in &samples {
        if s.pcpu < 0.05 && samples.len() > 20 {
            continue; // hide noise in big tables
        }
        println!(
            "{:>7} {:<6} {:>6.1} {:>10} {}",
            s.pid,
            s.state,
            s.pcpu,
            prof::human_bytes(s.rss_bytes),
            s.comm
        );
    }
    0
}

fn cmd_proc(args: &[String]) -> i32 {
    let Some(pid_s) = args.first() else { usage() };
    let Ok(pid) = pid_s.parse::<u32>() else {
        eprintln!("sigmaos-profiler: invalid pid '{pid_s}'");
        return 2;
    };
    match prof::proc_stat(pid) {
        Some(st) => {
            println!("pid:      {}", st.pid);
            println!("comm:     {}", st.comm);
            println!("state:    {}", st.state);
            println!("cpu_jiffies: {}", st.cpu_jiffies);
            println!("starttime:   {} jiffies", st.starttime);
            println!("rss:      {}", prof::human_bytes(prof::proc_rss(pid)));
            0
        }
        None => {
            eprintln!("sigmaos-profiler: no such process {pid}");
            1
        }
    }
}

fn cmd_cpus() -> i32 {
    println!("online cpus: {}", prof::cpu_count());
    println!(
        "clk_tck:     {} (env SIGMAOS_CLK_TCK)",
        std::env::var("SIGMAOS_CLK_TCK").unwrap_or_else(|_| "100".into())
    );
    0
}

fn cmd_status() -> i32 {
    let proc = std::env::var("SIGMAOS_PROC").unwrap_or_else(|_| "/proc".into());
    let p = std::path::Path::new(&proc);
    println!(
        "proc root: {} {}",
        proc,
        if p.join("stat").exists() {
            "(ok)"
        } else {
            "(missing)"
        }
    );
    let pids = prof::all_pids();
    println!("pids: {} process(es) visible", pids.len());
    match prof::system_jiffies() {
        Some(j) => println!("system jiffies: {j}"),
        None => println!("system jiffies: unavailable"),
    }
    0
}

fn cmd_doctor() -> i32 {
    let mut ok = true;
    let proc = std::env::var("SIGMAOS_PROC").unwrap_or_else(|_| "/proc".into());
    let p = std::path::Path::new(&proc);
    for f in ["stat", "cpuinfo"] {
        let good = p.join(f).exists();
        if !good {
            ok = false;
        }
        println!("[{}] {}/{}", if good { "ok" } else { "FAIL" }, proc, f);
    }
    let pids = prof::all_pids();
    println!("[ok] {} pid entries", pids.len());
    if let Some(pid) = pids.first() {
        let good = prof::proc_stat(*pid).is_some();
        if !good {
            ok = false;
        }
        println!(
            "[{}] proc_stat(pid {}) parses",
            if good { "ok" } else { "FAIL" },
            pid
        );
    }
    if ok {
        0
    } else {
        1
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let code = match args[0].as_str() {
        "top" => cmd_top(&args[1..]),
        "proc" => cmd_proc(&args[1..]),
        "cpus" => cmd_cpus(),
        "status" => cmd_status(),
        "doctor" => cmd_doctor(),
        "-h" | "--help" | "help" => usage(),
        other => {
            eprintln!("sigmaos-profiler: unknown command '{other}'");
            usage();
        }
    };
    std::process::exit(code);
}
