//! Budget bench for discovery alone (spec §7.9: the whole daemon idles at
//! ≤ 0.5 % of one core and ≤ 30 MB). Runs the real `Discovery` on the 2 s
//! tick, idle, and prints its own CPU % of one core and peak RSS. Not a
//! regular test: run it on purpose, in release, on a machine with several
//! hundred processes:
//!
//! ```text
//! cargo test --release -p porter --test discovery_budget -- --ignored --nocapture
//! ```
//!
//! `PORTER_BENCH_SECS` sets the duration (default 300). On Windows CPU time
//! is the process cycle time (`QueryProcessCycleTime`) converted with the
//! measured cycle rate: `GetProcessTimes` moves in 15.6 ms steps, too coarse
//! for this (spec §14, "Process metrics — result"). The full idle-budget
//! measurement of the daemon is T14.

use std::time::{Duration, Instant};

use porter::daemon::discovery::Discovery;

const TICK: Duration = Duration::from_secs(2);
const BUDGET_CPU_PERCENT: f64 = 0.5;

#[test]
#[ignore = "5-minute budget bench; run with --ignored --nocapture in release"]
fn discovery_idle_budget() {
    let secs: u64 = std::env::var("PORTER_BENCH_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let mut d = Discovery::new().expect("discovery");
    let processes = sysinfo_process_count();

    let cpu_start = own_cpu_seconds();
    let start = Instant::now();
    let mut next = start;
    let mut max_listeners = 0;
    let mut slowest = Duration::ZERO;
    while start.elapsed() < Duration::from_secs(secs) {
        let t = Instant::now();
        let (listeners, _) = d.refresh();
        slowest = slowest.max(t.elapsed());
        max_listeners = max_listeners.max(listeners.len());
        next += TICK;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    let wall = start.elapsed().as_secs_f64();
    let cpu = own_cpu_seconds() - cpu_start;
    let percent = cpu / wall * 100.0;
    let s = d.stats();
    println!(
        "discovery budget: os={} wall_s={wall:.1} processes={processes} listeners_max={max_listeners} \
         ticks={} owner_resolves={} process_reads={} cpu_s={cpu:.3} cpu_pct_one_core={percent:.3} \
         slowest_tick_ms={:.2} peak_rss_mb={:.1} last_error={:?}",
        std::env::consts::OS,
        s.ticks,
        s.owner_resolves,
        s.process_reads,
        slowest.as_secs_f64() * 1e3,
        peak_rss_bytes() as f64 / 1_048_576.0,
        d.last_error(),
    );
    assert!(
        percent < BUDGET_CPU_PERCENT,
        "discovery alone uses {percent:.3} % of one core, budget {BUDGET_CPU_PERCENT} %"
    );
}

fn sysinfo_process_count() -> usize {
    porter::daemon::metrics::Metrics::new()
        .expect("metrics")
        .refresh()
        .len()
}

#[cfg(unix)]
fn rusage() -> libc::rusage {
    // SAFETY: getrusage fills the struct it is given.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    }
}

#[cfg(unix)]
fn own_cpu_seconds() -> f64 {
    let u = rusage();
    let secs = |tv: libc::timeval| tv.tv_sec as f64 + tv.tv_usec as f64 / 1e6;
    secs(u.ru_utime) + secs(u.ru_stime)
}

#[cfg(unix)]
fn peak_rss_bytes() -> u64 {
    let max = rusage().ru_maxrss as u64;
    // ru_maxrss is in bytes on macOS and in kilobytes on Linux.
    if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    }
}

#[cfg(windows)]
fn own_cpu_seconds() -> f64 {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime;
    static CYCLES_PER_SECOND: OnceLock<f64> = OnceLock::new();
    let cycles = || {
        let mut c: u64 = 0;
        // SAFETY: the pseudo-handle of the current process is always valid.
        unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut c) };
        c
    };
    // The cycle counter runs at the TSC rate: measure it once on a busy loop.
    let rate = *CYCLES_PER_SECOND.get_or_init(|| {
        let (c0, t0) = (cycles(), Instant::now());
        while t0.elapsed() < Duration::from_millis(300) {
            std::hint::spin_loop();
        }
        (cycles() - c0) as f64 / t0.elapsed().as_secs_f64()
    });
    cycles() as f64 / rate
}

#[cfg(windows)]
fn peak_rss_bytes() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the struct is sized as the call expects.
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
        pmc.PeakWorkingSetSize as u64
    }
}
