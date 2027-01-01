# SigmaOS-profiler

Process sampling profiler — /proc stat sampling, per-process CPU%, top report

**Status:** Beta · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `proc-sampling`, `cpu-percent`, `process-table`, `rss-report`
- **Depends on:** none declared
- **Test evidence:** `cargo test: 10 tests green (fixture /proc tree); clippy -D warnings clean; live top verified 385 procs`
- **Next milestone:** Cumulative mode; --sort/--filter; speedscope export

## Overview

Process sampling profiler for SigmaOS — top-style per-process CPU%
computed from `/proc/<pid>/stat` jiffies deltas. No ptrace, no perf,
no root required for own-user visibility.

## Features

- **Jiffies-based sampling**: `utime + stime` deltas between passes,
  normalized by elapsed wall time and `CLK_TCK` (100 Hz standard,
  `SIGMAOS_CLK_TCK` override).
- **Per-process report**: PID, state, %CPU (of one CPU, top convention —
  can exceed 100% on multi-threaded processes), VmRSS, comm.
- **Robust `/proc/<pid>/stat` parser**: handles comm fields containing
  spaces and parentheses via last-`)` split.
- **System context**: online CPU count from `cpuN` lines in `/proc/stat`,
  aggregate jiffies.
- **Fixture-friendly**: `SIGMAOS_PROC` env override for tests.

## Usage

```sh
sigmaos-profiler top                     # 1s sample, all processes
sigmaos-profiler top --duration 5 --interval 500
sigmaos-profiler top --pid 1234 --json   # single process, JSON
sigmaos-profiler proc 1234               # one-process detail
sigmaos-profiler cpus                    # CPU count + clk_tck
sigmaos-profiler status / doctor         # diagnostics
```

## Development

```sh
cargo build
cargo test          # 10 tests: stat parsing, fixture proc sampling, cpu_count
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
```

## Known limitations

- Sampling profiler, not a tracing profiler — no call stacks, no per-
  function attribution, no kernel-side data.
- First pass reports 0% CPU (needs a delta); `--once` does two quick
  passes automatically.
- CPU% is per-one-CPU units (top convention); not normalized to total
  system capacity.
- Processes exiting between passes silently drop out.
- No I/O or memory-bandwidth metrics (only CPU jiffies + VmRSS).

## See Also

- `SigmaOS-powertop` — power/top statistics
- `SigmaOS-system-cleaner` — junk scanning
- `SigmaOS-lm-sensors` — hardware sensor readout

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-profiler)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
