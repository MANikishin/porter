//! Discovery runs in-process: it never starts `lsof`, `netstat`, `ss`, `ps`
//! or anything else (spec §7.1). This file is its own test binary, with no
//! other test in it that starts processes, so a child seen here can only
//! come from discovery.

/// On unix every child that exits sends SIGCHLD to its parent: count them
/// while discovery and metrics run, and check `waitpid` finds no child.
#[test]
#[cfg_attr(
    windows,
    ignore = "Windows has no SIGCHLD; covered there by discovery_sources_never_start_a_process"
)]
fn refresh_spawns_no_child_processes() {
    #[cfg(unix)]
    {
        use porter::daemon::discovery::Discovery;
        use porter::daemon::metrics::Metrics;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CHILD_SIGNALS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn on_sigchld(_: libc::c_int) {
            CHILD_SIGNALS.fetch_add(1, Ordering::SeqCst);
        }
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_sigchld as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            assert_eq!(
                libc::sigaction(libc::SIGCHLD, &action, std::ptr::null_mut()),
                0
            );
        }

        // Prove the probe works: a real child is counted.
        let probe = std::process::Command::new("true")
            .status()
            .expect("run true");
        assert!(probe.success());
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(
            CHILD_SIGNALS.load(Ordering::SeqCst) >= 1,
            "the probe sees children"
        );
        CHILD_SIGNALS.store(0, Ordering::SeqCst);

        let mut d = Discovery::new().expect("discovery");
        let mut m = Metrics::new().expect("metrics");
        for _ in 0..5 {
            d.refresh();
            m.refresh();
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(
            CHILD_SIGNALS.load(Ordering::SeqCst),
            0,
            "a child process was started"
        );
        let reaped = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
        assert_eq!(reaped, -1, "no child to reap");
    }
}

/// On every OS: the discovery sources never mention a way to start a process.
#[test]
fn discovery_sources_never_start_a_process() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/daemon");
    let mut files = vec![
        src.join("discovery.rs"),
        src.join("metrics.rs"),
        src.join("process_tree.rs"),
        src.join("classify.rs"),
    ];
    for entry in std::fs::read_dir(src.join("discovery")).unwrap() {
        files.push(entry.unwrap().path());
    }
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for banned in [
            "process::Command",
            "Command::new",
            "CreateProcess",
            "posix_spawn",
            "fork(",
        ] {
            assert!(
                !text.contains(banned),
                "{} mentions {banned}",
                file.display()
            );
        }
    }
}
