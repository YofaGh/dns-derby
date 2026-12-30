use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    GetBestInterfaceEx, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};

use crate::Adapter;

const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_PROP_VIRTUAL: u32 = 53;
const IF_TYPE_TUNNEL: u32 = 131;

struct Details {
    adapter: Adapter,
    loopback: bool,
    up: bool,
    has_gateway: bool,
    metric: u32,
    dns: Vec<IpAddr>,
}

pub fn adapters() -> io::Result<Vec<Adapter>> {
    Ok(details()?.into_iter().map(|d| d.adapter).collect())
}

/// The adapters that lead somewhere: with a gateway, or a VPN tunnel. Virtual machine switches have neither.
pub fn connected_adapters() -> io::Result<Vec<Adapter>> {
    let leads_somewhere = |d: &Details| d.up && !d.loopback && (d.has_gateway || d.adapter.is_tunnel);
    Ok(details()?.into_iter().filter(leads_somewhere).map(|d| d.adapter).collect())
}

/// The connected adapter that reaches the internet, ignoring VPN tunnels.
// shortcut: compares interface metrics only, not route metrics; switch to GetIpForwardTable2 if two
// connected adapters ever get picked in the wrong order.
pub fn active_adapter() -> io::Result<Adapter> {
    details()?
        .into_iter()
        .filter(|d| d.up && d.has_gateway && !d.adapter.is_tunnel)
        .min_by_key(|d| d.metric)
        .map(|d| d.adapter)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No connected network adapter was found"))
}

/// Whether internet traffic currently leaves through a VPN tunnel.
pub fn route_uses_tunnel() -> io::Result<bool> {
    let mut to = SOCKADDR_IN { sin_family: AF_INET, ..Default::default() };
    to.sin_addr.S_un.S_addr = u32::from_ne_bytes([1, 1, 1, 1]);
    let mut index = 0;
    // SAFETY: `to` is a valid IPv4 socket address and `index` outlives the call.
    let error = unsafe { GetBestInterfaceEx((&raw const to).cast(), &mut index) };
    if error != ERROR_SUCCESS.0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    Ok(adapters()?.iter().any(|a| a.index == index && a.is_tunnel))
}

/// The DNS servers Windows uses on this adapter, including ones from the router.
pub fn effective_dns(adapter_id: &str) -> io::Result<Vec<IpAddr>> {
    details()?
        .into_iter()
        .find(|d| d.adapter.id.eq_ignore_ascii_case(adapter_id))
        .map(|d| d.dns)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "The network adapter is gone"))
}

fn is_tunnel(if_type: u32, description: &str) -> bool {
    matches!(if_type, IF_TYPE_PPP | IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL)
        || description.contains("TAP-Windows Adapter")
}

fn details() -> io::Result<Vec<Details>> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut size: u32 = 16 * 1024;
    loop {
        // u64s keep the buffer aligned for the adapter structs.
        let mut buffer = vec![0u64; size.div_ceil(8) as usize];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points to `size` writable bytes.
        let error = unsafe { GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(first), &mut size) };
        if error == ERROR_BUFFER_OVERFLOW.0 {
            continue; // `size` now holds what is needed
        }
        if error == ERROR_NO_DATA.0 {
            return Ok(Vec::new());
        }
        if error != ERROR_SUCCESS.0 {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        // SAFETY: on success Windows filled the buffer with a list whose pointers stay inside it.
        return unsafe { read_list(first) };
    }
}

unsafe fn read_list(mut next: *const IP_ADAPTER_ADDRESSES_LH) -> io::Result<Vec<Details>> {
    let mut found = Vec::new();
    // SAFETY: the caller passes a list written by GetAdaptersAddresses, still in memory.
    unsafe {
        while let Some(a) = next.as_ref() {
            let text = |p: windows::core::PWSTR| {
                if p.is_null() { String::new() } else { p.to_hstring().to_string_lossy() }
            };
            let v4_index = a.Anonymous1.Anonymous.IfIndex;
            let mut dns = Vec::new();
            let mut server = a.FirstDnsServerAddress;
            while let Some(s) = server.as_ref() {
                dns.extend(ip_of(&s.Address));
                server = s.Next;
            }
            found.push(Details {
                adapter: Adapter {
                    id: a.AdapterName.to_string().map_err(io::Error::other)?,
                    name: text(a.FriendlyName),
                    index: if v4_index != 0 { v4_index } else { a.Ipv6IfIndex },
                    is_tunnel: is_tunnel(a.IfType, &text(a.Description)),
                },
                loopback: a.IfType == IF_TYPE_LOOPBACK,
                up: a.OperStatus == IfOperStatusUp,
                has_gateway: !a.FirstGatewayAddress.is_null(),
                metric: if v4_index != 0 { a.Ipv4Metric } else { a.Ipv6Metric },
                dns,
            });
            next = a.Next;
        }
    }
    Ok(found)
}

unsafe fn ip_of(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
    // SAFETY: the family says which struct the pointer refers to.
    unsafe {
        let socket = address.lpSockaddr.as_ref()?;
        match socket.sa_family {
            AF_INET => {
                let v4 = address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned();
                Some(Ipv4Addr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes()).into())
            }
            AF_INET6 => {
                let v6 = address.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned();
                Some(Ipv6Addr::from(v6.sin6_addr.u.Byte).into())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_tunnels() {
        for if_type in [23, 53, 131] {
            assert!(is_tunnel(if_type, "anything"));
        }
        assert!(is_tunnel(6, "TAP-Windows Adapter V9"));
        assert!(!is_tunnel(6, "Hyper-V Virtual Ethernet Adapter"));
        assert!(!is_tunnel(71, "Intel(R) Wi-Fi 6 AX201 160MHz"));
    }
}
