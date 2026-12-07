//! CPU and memory summed over a process tree (spec §7.7): a service is its
//! wrapper plus every descendant (`npm` → `sh` → `node`).

use std::collections::{HashMap, HashSet};

use super::discovery::ProcessTable;

/// Summed usage of a tree. `cpu` is in percent of one core, like
/// [`super::discovery::ProcessInfo::cpu`]; `rss` is in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub cpu: f32,
    pub rss: u64,
}

/// Usage of `root_pid` and all its descendants in `table`. A root that is not
/// in the table has zero usage.
pub fn tree_usage(table: &ProcessTable, root_pid: u32) -> Usage {
    forest_usage(table, [root_pid])
}

/// Usage of the union of the trees under `roots`: a process in several trees
/// (one process on two ports, a tree inside another) counts once.
pub fn forest_usage(table: &ProcessTable, roots: impl IntoIterator<Item = u32>) -> Usage {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for proc in table.iter() {
        if let Some(ppid) = proc.ppid {
            children.entry(ppid).or_default().push(proc.pid);
        }
    }
    let mut usage = Usage::default();
    // Each PID is counted once, so a parent cycle left by PID reuse ends too.
    let mut seen = HashSet::new();
    let mut stack: Vec<u32> = roots.into_iter().collect();
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        let Some(proc) = table.get(pid) else { continue };
        usage.cpu += proc.cpu;
        usage.rss += proc.rss;
        stack.extend(children.get(&pid).into_iter().flatten());
    }
    usage
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::discovery::ProcessInfo;

    fn p(pid: u32, ppid: Option<u32>, cpu: f32, rss: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            pgid: None,
            start_time: 1_700_000_000,
            cwd: None,
            name: format!("demo-{pid}"),
            cpu,
            rss,
        }
    }

    #[test]
    fn forest_usage_counts_a_shared_process_once() {
        let table: ProcessTable = [
            p(100, Some(1), 1.0, 10_000),
            p(101, Some(100), 2.0, 20_000),
            p(200, Some(1), 4.0, 40_000),
        ]
        .into_iter()
        .collect();
        // 100 twice, and 101 inside 100's tree: each counts once.
        assert_eq!(
            forest_usage(&table, [100, 100, 101, 200]),
            Usage {
                cpu: 7.0,
                rss: 70_000
            }
        );
        assert_eq!(forest_usage(&table, []), Usage::default());
    }

    #[test]
    fn tree_usage_sums_wrapper_and_children() {
        let table: ProcessTable = [
            p(1, None, 0.5, 1_000),
            p(100, Some(1), 1.0, 10_000),   // wrapper (npm)
            p(101, Some(100), 2.0, 20_000), // sh
            p(102, Some(101), 4.0, 40_000), // node
            p(103, Some(100), 0.25, 5_000), // a second child
            p(200, Some(1), 8.0, 80_000),   // unrelated
        ]
        .into_iter()
        .collect();
        assert_eq!(
            tree_usage(&table, 100),
            Usage {
                cpu: 7.25,
                rss: 75_000
            }
        );
        assert_eq!(
            tree_usage(&table, 102),
            Usage {
                cpu: 4.0,
                rss: 40_000
            }
        );
    }

    #[test]
    fn tree_usage_of_unknown_root_is_zero() {
        let table: ProcessTable = [p(100, None, 1.0, 10)].into_iter().collect();
        assert_eq!(tree_usage(&table, 999), Usage::default());
    }

    #[test]
    fn tree_usage_survives_a_parent_cycle() {
        // PID reuse can make a stale parent link point back into the tree.
        let table: ProcessTable = [
            p(100, Some(102), 1.0, 10),
            p(101, Some(100), 1.0, 10),
            p(102, Some(101), 1.0, 10),
        ]
        .into_iter()
        .collect();
        assert_eq!(tree_usage(&table, 100), Usage { cpu: 3.0, rss: 30 });
    }
}
