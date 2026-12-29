use std::ffi::c_void;
use std::io;
use std::net::IpAddr;
use std::time::Duration;

use windows::Win32::Foundation::{GetLastError, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_SUCCESS, Icmp6CreateFile, Icmp6SendEcho2, IcmpCloseHandle,
    IcmpCreateFile, IcmpSendEcho,
};
use windows::Win32::Networking::WinSock::{AF_INET6, SOCKADDR_IN6};

const PAYLOAD: [u8; 32] = [b'd'; 32];
/// Windows reports "timed out" and "unreachable" as errors in this range.
const IP_STATUS_ERRORS: std::ops::RangeInclusive<u32> = 11000..=11050;

struct Icmp(HANDLE);

impl Drop for Icmp {
    fn drop(&mut self) {
        // SAFETY: the handle came from Icmp(6)CreateFile and is closed once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

/// One ping. `Ok(None)` means no reply. Uses the Windows ping API because raw sockets need admin.
pub fn ping(ip: IpAddr, timeout: Duration) -> io::Result<Option<Duration>> {
    // u64s keep the buffer aligned for the reply structs, with room for the payload and an ICMP error.
    let mut buffer = [0u64; 32];
    let size = size_of_val(&buffer) as u32;
    let reply = buffer.as_mut_ptr().cast::<c_void>();
    let timeout = timeout.as_millis().try_into().unwrap_or(u32::MAX);
    let data = PAYLOAD.as_ptr().cast::<c_void>();
    let length = PAYLOAD.len() as u16;

    // SAFETY: every pointer refers to a local that outlives these synchronous calls, sizes match the
    // buffers, and a reply struct is only read after the call reported at least one reply.
    let (status, millis) = unsafe {
        match ip {
            IpAddr::V4(ip) => {
                let icmp = Icmp(IcmpCreateFile()?);
                let address = u32::from_ne_bytes(ip.octets());
                if IcmpSendEcho(icmp.0, address, data, length, None, reply, size, timeout) == 0 {
                    return no_reply(GetLastError().0);
                }
                let r = reply.cast::<ICMP_ECHO_REPLY>().read_unaligned();
                (r.Status, r.RoundTripTime)
            }
            IpAddr::V6(ip) => {
                let icmp = Icmp(Icmp6CreateFile()?);
                let source = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                let mut target = source;
                target.sin6_addr.u.Byte = ip.octets();
                if Icmp6SendEcho2(
                    icmp.0, None, None, None, &source, &target, data, length, None, reply, size, timeout,
                ) == 0
                {
                    return no_reply(GetLastError().0);
                }
                let r = reply.cast::<ICMPV6_ECHO_REPLY_LH>().read_unaligned();
                (r.Status, r.RoundTripTime)
            }
        }
    };
    Ok((status == IP_SUCCESS).then(|| Duration::from_millis(millis.into())))
}

fn no_reply(error: u32) -> io::Result<Option<Duration>> {
    if IP_STATUS_ERRORS.contains(&error) { Ok(None) } else { Err(io::Error::from_raw_os_error(error as i32)) }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn ping_loopback_v4() {
        let reply = super::ping([127, 0, 0, 1].into(), Duration::from_secs(1)).unwrap();
        assert!(reply.is_some());
    }
}
