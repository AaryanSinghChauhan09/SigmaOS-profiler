# STATUS — SigmaOS-profiler

## State

**Beta** — working sampling profiler verified on the live host
(385 processes enumerated, real CPU% deltas over 2s window).

## Implemented

- `parse_stat`: comm-with-parens-safe `/proc/<pid>/stat` parser
  (utime+stime jiffies, state, starttime)
- `proc_rss`: VmRSS from `/proc/<pid>/status`
- `all_pids`/`proc_stat`/`system_jiffies`/`cpu_count`: procfs readers
  with `SIGMAOS_PROC` fixture override
- `sample_once`/`top`: delta-based CPU% sampling, sorted desc
- CLI: `top` (`--interval/--duration/--pid/--json/--once`), `proc`,
  `cpus`, `status`, `doctor`

## Verification

- `cargo test`: 10 tests green — stat parsing edge cases (comm with
  parens/spaces, truncated input), fixture `/proc` tree end-to-end
  (pids, rss, system jiffies, cpu_count), pcpu delta math
- `cargo clippy --all-targets --all-features -- -D warnings`: clean
- `cargo fmt --check`: clean
- Live: `top --duration 2` on real `/proc` — cinnamon/Xorg/devin/
  firefox ranked by real CPU%; `proc $$` detail correct

## Bugs caught during development

- `cpu_count()` counted `available_parallelism` instead of `cpuN` lines:
  `l[3..].chars().all(digit)` fails on "cpu0 50 0 ..." (space after
  index) — fixed to check digit immediately after "cpu" prefix and
  exclude the aggregate "cpu " line.
- Test fixtures initially placed utime/stime/starttime at wrong field
  indices — realigned to proc(5) stat field numbering.

## Known limitations

- No stacks/tracing; sampling-only CPU% + RSS
- First sample always 0% (delta-based by design)
- No per-thread or cgroup-level breakdown

## Next milestones

- Optional cumulative mode (total jiffies since start, top-style)
- `--sort` by rss/state; filter by user or comm regex
- Export to speedscope/pprof formats for external analysis
