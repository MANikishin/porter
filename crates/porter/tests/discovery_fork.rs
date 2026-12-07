//! A daemonizing server: the parent binds, forks and exits; the child keeps
//! the socket. Same socket, new owner: discovery must move the listener to
//! the child on the next tick, never keep the dead parent's PID (a stop of
//! a foreign process would aim at it). Its own test binary: other tests
//! binding ports in parallel would change the key set and hide the bug.

mod common;

#[test]
#[cfg_attr(
    windows,
    ignore = "fork does not exist on Windows; a restart on the same port is covered by owner_and_its_parent_found_for_child_on_7724"
)]
fn owner_follows_fork_and_parent_exit_on_7725() {
    #[cfg(unix)]
    {
        use common::{owners_of, refresh_until, spawn_helper, Helpers};
        use porter::daemon::discovery::Discovery;

        let (mut parent, line) = spawn_helper("fork:7725");
        let parent_pid = parent.id();
        let child_pid: u32 = line
            .split_whitespace()
            .find_map(|w| w.strip_prefix("child="))
            .expect("child pid")
            .parse()
            .unwrap();
        let _guard = Helpers(vec![], vec![child_pid, parent_pid]);

        let mut d = Discovery::new().expect("discovery");
        let (listeners, _) = refresh_until(&mut d, |l, _| owners_of(l, 7725).contains(&parent_pid));
        assert!(
            owners_of(&listeners, 7725).contains(&parent_pid),
            "{listeners:?}"
        );

        drop(parent.stdin.take()); // the parent exits
        parent.wait().unwrap();
        // Strictly the next tick.
        let (listeners, table) = d.refresh();
        assert_eq!(
            owners_of(&listeners, 7725),
            vec![child_pid],
            "only the live child owns 7725"
        );
        assert!(table.get(child_pid).is_some(), "the child's data is read");
        assert!(
            table.get(parent_pid).is_none(),
            "the dead parent left the table"
        );
    }
}

#[test]
#[ignore = "helper process for the other tests in this file, started by them"]
fn helper() {
    common::run_helper();
}
