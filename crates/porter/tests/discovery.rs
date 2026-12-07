//! Live discovery on this machine: real sockets on Porter's test ports
//! (7722–7724) and real child processes. The children are this test binary
//! started again in a helper role (see `helper`).

mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::PathBuf;
use std::time::Duration;

use common::{owners_of, refresh_until, spawn_helper, Helpers};
use porter::daemon::discovery::{Discovery, Listener};
use porter::daemon::metrics::Metrics;
use porter::daemon::process_tree::tree_usage;

fn real(path: &std::path::Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[test]
fn listener_found_for_test_server_on_7722() {
    let me = std::process::id();
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 7722)).expect("bind 127.0.0.1:7722");
    let want = Listener {
        port: 7722,
        pid: me,
        addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
    };

    let mut d = Discovery::new().expect("discovery");
    let (listeners, table) = refresh_until(&mut d, |l, _| l.contains(&want));
    assert!(
        listeners.contains(&want),
        "7722 not found in {listeners:?}; error: {:?}",
        d.last_error()
    );
    assert_eq!(d.last_error(), None);

    let info = table.get(me).expect("the owner is in the table");
    assert_eq!(info.pid, me);
    assert!(info.ppid.is_some(), "parent known");
    assert!(info.start_time > 0, "a start time mark");
    assert_eq!(
        Some(info.start_time),
        porter::daemon::discovery::start_time_of(me),
        "the same mark the supervisor compares"
    );
    assert!(!info.name.is_empty());
    let cwd = info.cwd.as_deref().expect("own cwd is readable");
    assert_eq!(real(cwd), real(&std::env::current_dir().unwrap()));
    assert!(
        table.get(info.ppid.unwrap()).is_some() || info.ppid == Some(1),
        "the owner's parent is in the table too"
    );
    #[cfg(unix)]
    assert!(info.pgid.is_some());

    drop(server);
    let (listeners, _) = refresh_until(&mut d, |l, _| {
        !l.iter().any(|x| x.port == 7722 && x.pid == me)
    });
    assert!(
        !listeners.iter().any(|x| x.port == 7722 && x.pid == me),
        "closed socket is gone"
    );
}

#[test]
fn listener_found_on_ipv6_loopback_7723() {
    let me = std::process::id();
    let _server = TcpListener::bind((Ipv6Addr::LOCALHOST, 7723)).expect("bind [::1]:7723");
    let want = Listener {
        port: 7723,
        pid: me,
        addr: IpAddr::V6(Ipv6Addr::LOCALHOST),
    };
    let mut d = Discovery::new().expect("discovery");
    let (listeners, _) = refresh_until(&mut d, |l, _| l.contains(&want));
    assert!(
        listeners.contains(&want),
        "[::1]:7723 not found in {listeners:?}"
    );
}

#[test]
fn owner_and_its_parent_found_for_child_on_7724() {
    let me = std::process::id();
    let (child, line) = spawn_helper("listen:7724");
    let pid = child.id();
    let _guard = Helpers(vec![child], vec![]);
    assert_eq!(line, format!("pid={pid}"));

    let mut d = Discovery::new().expect("discovery");
    let (listeners, table) = refresh_until(&mut d, |l, t| {
        l.iter().any(|x| x.port == 7724 && x.pid == pid) && t.get(pid).is_some()
    });
    assert!(
        listeners.iter().any(|x| x.port == 7724 && x.pid == pid),
        "{listeners:?}"
    );
    let info = table.get(pid).expect("child in the table");
    assert_eq!(info.ppid, Some(me));
    assert!(
        table.get(me).is_some(),
        "the owner's parent is read as well"
    );

    // The service restarts on the same port as a new process. On Windows the
    // owner PID is the socket's identity, so this is how a restart shows.
    drop(_guard);
    let (again, _) = spawn_helper("listen:7724");
    let new_pid = again.id();
    let _guard = Helpers(vec![again], vec![]);
    let (listeners, _) = refresh_until(&mut d, |l, _| owners_of(l, 7724) == vec![new_pid]);
    assert_eq!(
        owners_of(&listeners, 7724),
        vec![new_pid],
        "the restarted owner replaces the old one"
    );
}

#[test]
fn tree_usage_sums_live_wrapper_and_grandchild() {
    let (wrapper, line) = spawn_helper("wrapper");
    let wrapper_pid = wrapper.id();
    let leaf_pid: u32 = line.strip_prefix("pid=").unwrap().parse().unwrap();
    let _guard = Helpers(vec![wrapper], vec![leaf_pid]);

    let mut metrics = Metrics::new().expect("metrics");
    metrics.refresh();
    std::thread::sleep(Duration::from_millis(300));
    let table = metrics.refresh();
    let w = table
        .get(wrapper_pid)
        .expect("wrapper in the metrics table");
    let leaf = table
        .get(leaf_pid)
        .expect("grandchild in the metrics table");
    assert_eq!(leaf.ppid, Some(wrapper_pid));
    assert!(w.rss > 0 && leaf.rss > 0, "RSS read");
    let usage = tree_usage(&table, wrapper_pid);
    assert_eq!(usage.rss, w.rss + leaf.rss);
    assert!((usage.cpu - (w.cpu + leaf.cpu)).abs() < 1e-3);
}

/// Not a test: the helper role of a child process, see `common::run_helper`.
#[test]
#[ignore = "helper process for the other tests in this file, started by them"]
fn helper() {
    common::run_helper();
}
