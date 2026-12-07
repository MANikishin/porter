//! One process closes a socket and opens another on the same descriptor
//! number: POSIX hands out the lowest free number, so a dev server that
//! opens any socket before `listen()`, or rebinds in-process, does this.
//! Discovery must see the new socket. Its own test binary with one test, so
//! no other thread takes the freed descriptor number in between.

use std::net::{Ipv4Addr, TcpListener, UdpSocket};

use porter::daemon::discovery::{Discovery, Listener, FULL_RECHECK_TICKS};

fn mine(listeners: &[Listener], port: u16) -> bool {
    listeners
        .iter()
        .any(|l| l.port == port && l.pid == std::process::id())
}

/// This process's listening ports, for assert messages.
fn my_ports(listeners: &[Listener]) -> Vec<u16> {
    listeners
        .iter()
        .filter(|l| l.pid == std::process::id())
        .map(|l| l.port)
        .collect()
}

#[test]
fn reused_descriptor_is_read_again() {
    let mut d = Discovery::new().expect("discovery");

    // (a) A listener on 7722 closes; a listener on 7723 takes its number.
    let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 7722)).unwrap();
    let (listeners, _) = d.refresh();
    assert!(mine(&listeners, 7722), "{:?}", my_ports(&listeners));
    drop(first);
    let second = TcpListener::bind((Ipv4Addr::LOCALHOST, 7723)).unwrap();
    let (listeners, _) = d.refresh();
    assert!(
        !mine(&listeners, 7722),
        "no ghost 7722: {:?}",
        my_ports(&listeners)
    );
    assert!(
        mine(&listeners, 7723),
        "7723 seen on the next tick: {:?}",
        my_ports(&listeners)
    );
    drop(second);

    // (b) A UDP socket closes; a TCP listener on 7724 takes its number.
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 7724)).unwrap();
    d.refresh();
    drop(udp);
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 7724)).unwrap();
    let seen = (0..FULL_RECHECK_TICKS).any(|_| mine(&d.refresh().0, 7724));
    assert!(seen, "7724 seen within {FULL_RECHECK_TICKS} ticks");
    drop(tcp);
    let (listeners, _) = d.refresh();
    assert!(!mine(&listeners, 7724), "closed listener gone");
}
