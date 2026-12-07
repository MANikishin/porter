//! Windows: `GetExtendedTcpTable` with `TCP_TABLE_OWNER_PID_LISTENER`, IPv4
//! and IPv6. The table carries the owner PID, so nothing is resolved later
//! (spec §14, "Listener discovery"). The table has no socket handle; the
//! owner PID stands for the socket identity.

use std::io;
use std::mem::{offset_of, size_of};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use super::{SocketRow, SocketTable};

pub(crate) struct TcpTable;

impl SocketTable for TcpTable {
    fn read(&mut self) -> io::Result<Vec<SocketRow>> {
        let mut rows = Vec::new();

        let v4 = table(u32::from(AF_INET))?;
        for r in entries::<MIB_TCPROW_OWNER_PID>(&v4, offset_of!(MIB_TCPTABLE_OWNER_PID, table)) {
            rows.push(row(
                r.dwLocalPort,
                IpAddr::V4(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())),
                r.dwOwningPid,
            ));
        }
        let v6 = table(u32::from(AF_INET6))?;
        for r in entries::<MIB_TCP6ROW_OWNER_PID>(&v6, offset_of!(MIB_TCP6TABLE_OWNER_PID, table)) {
            rows.push(row(
                r.dwLocalPort,
                IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)),
                r.dwOwningPid,
            ));
        }
        Ok(rows)
    }
}

/// The port sits in the low 16 bits in network order.
fn row(local_port: u32, addr: IpAddr, pid: u32) -> SocketRow {
    SocketRow {
        port: u16::from_be(local_port as u16),
        id: u64::from(pid),
        addr,
        owners: vec![pid],
    }
}

/// The raw table for one address family, in a buffer aligned for its rows.
fn table(family: u32) -> io::Result<Vec<u64>> {
    let mut size: u32 = 0;
    let mut buf: Vec<u64> = Vec::new();
    // The table can grow between the size query and the read: retry a few times.
    for _ in 0..5 {
        // SAFETY: `buf` holds at least `size` bytes; the call writes at most that.
        let code = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut size,
                0,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match code {
            NO_ERROR => return Ok(buf),
            ERROR_INSUFFICIENT_BUFFER => buf.resize((size as usize).div_ceil(8) + 1, 0),
            other => return Err(io::Error::from_raw_os_error(other as i32)),
        }
    }
    Err(io::Error::other(
        "the TCP table kept growing while being read",
    ))
}

/// The rows after the `dwNumEntries` header, bounded by the buffer.
fn entries<Row: Copy>(buf: &[u64], rows_at: usize) -> Vec<Row> {
    let bytes = std::mem::size_of_val(buf);
    if bytes < rows_at {
        return Vec::new();
    }
    // SAFETY: the buffer starts with the u32 entry count.
    let count = unsafe { *buf.as_ptr().cast::<u32>() } as usize;
    let count = count.min((bytes - rows_at) / size_of::<Row>());
    // SAFETY: `count` rows fit in the buffer after `rows_at`, and the buffer
    // is 8-byte aligned, enough for these u32 / u8 rows.
    unsafe {
        let first = buf.as_ptr().cast::<u8>().add(rows_at).cast::<Row>();
        std::slice::from_raw_parts(first, count).to_vec()
    }
}
