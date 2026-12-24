#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn is_authorized_local_peer(peer_port: u16, local_port: u16) -> bool {
    use std::collections::HashMap;
    use std::mem::size_of;
    use std::net::Ipv4Addr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let current_pid = std::process::id();
    let loopback_be = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());

    let mut size: u32 = 0;
    // SAFETY: Passing null buffer with `size = 0` queries required buffer byte length.
    let status = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if status != ERROR_INSUFFICIENT_BUFFER || size < size_of::<u32>() as u32 {
        return false;
    }

    let mut buf = vec![0u8; size as usize];
    // SAFETY: `buf` is at least `size` bytes long and writable.
    let status = unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr().cast(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if status != NO_ERROR || (size as usize) < size_of::<u32>() {
        return false;
    }

    // SAFETY: `buf` has at least `size_of::<u32>()` bytes containing `dwNumEntries`.
    let count = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<u32>()) } as usize;
    let rows_offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    let row_size = size_of::<MIB_TCPROW_OWNER_PID>();
    if rows_offset + count.saturating_mul(row_size) > buf.len() {
        return false;
    }

    let mut owner_pid: Option<u32> = None;
    for i in 0..count {
        let ptr = unsafe {
            buf.as_ptr()
                .add(rows_offset + i * row_size)
                .cast::<MIB_TCPROW_OWNER_PID>()
        };
        // SAFETY: Bounds checked above for every `i < count`.
        let row = unsafe { std::ptr::read_unaligned(ptr) };
        let row_local_port = u16::from_be_bytes((row.dwLocalPort as u16).to_ne_bytes());
        let row_remote_port = u16::from_be_bytes((row.dwRemotePort as u16).to_ne_bytes());
        if row.dwLocalAddr == loopback_be
            && row.dwRemoteAddr == loopback_be
            && row_local_port == peer_port
            && row_remote_port == local_port
        {
            owner_pid = Some(row.dwOwningPid);
            break;
        }
    }

    let Some(pid) = owner_pid else {
        return false;
    };
    if pid == current_pid {
        return true;
    }

    // SAFETY: Snapshot of all processes requires no preconditions and returns a handle or INVALID_HANDLE_VALUE.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }

    let mut parent_map: HashMap<u32, u32> = HashMap::new();
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    // SAFETY: `snapshot` is valid and `entry.dwSize` is initialized.
    if unsafe { Process32FirstW(snapshot, &mut entry) } != 0 {
        loop {
            parent_map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            // SAFETY: `snapshot` and `entry` remain valid throughout enumeration.
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
    }
    // SAFETY: `snapshot` is a valid handle returned by `CreateToolhelp32Snapshot`.
    unsafe {
        CloseHandle(snapshot);
    }

    let mut cursor = pid;
    for _ in 0..32 {
        let Some(&parent) = parent_map.get(&cursor) else {
            return false;
        };
        if parent == current_pid {
            return true;
        }
        if parent == 0 || parent == cursor {
            return false;
        }
        cursor = parent;
    }
    false
}

#[cfg(not(target_os = "windows"))]
pub fn is_authorized_local_peer(_peer_port: u16, _local_port: u16) -> bool {
    true
}
