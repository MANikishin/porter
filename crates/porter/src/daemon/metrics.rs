//! CPU and RAM of every process, for per-tree sums (spec §7.7). Read on
//! demand only: the daemon calls [`Metrics::refresh`] while the UI is
//! connected, never on an idle tick (spec §14, "Process metrics — result").

use std::io;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use super::discovery::{process, ProcessTable};

/// Holds the previous sample: CPU percent is the change between two calls.
pub struct Metrics {
    sys: System,
}

impl Metrics {
    pub fn new() -> io::Result<Metrics> {
        Ok(Metrics {
            sys: process::new_system()?,
        })
    }

    /// Every process with its parent, start time, name, CPU (percent of one
    /// core since the previous call; zero on the first call) and RSS. The
    /// cwd is not read here and is `None`. Sum a tree with
    /// [`super::process_tree::tree_usage`].
    pub fn refresh(&mut self) -> ProcessTable {
        let kind = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cpu()
            .with_memory();
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        self.sys.processes().values().map(process::info).collect()
    }
}
