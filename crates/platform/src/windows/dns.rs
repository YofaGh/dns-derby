use std::io;
use std::net::IpAddr;

use windows::Win32::NetworkManagement::IpHelper::{
    DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_IPV6, FreeInterfaceDnsSettings,
    GetInterfaceDnsSettings,
};
use windows::core::{GUID, PWSTR};

use crate::{DnsState, FamilyDns};

/// The DNS servers set by hand on this adapter. Needs no admin.
pub fn configured_dns(adapter_id: &str) -> io::Result<DnsState> {
    let adapter = parse_guid(adapter_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Not a network adapter ID"))?;
    Ok(DnsState { v4: read_family(adapter, 0)?, v6: read_family(adapter, DNS_SETTING_IPV6.into())? })
}

fn read_family(adapter: GUID, flags: u64) -> io::Result<FamilyDns> {
    let mut settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        Flags: flags,
        ..Default::default()
    };
    // SAFETY: `settings` is a valid version 1 struct. Its strings are read before they are freed, once.
    unsafe {
        GetInterfaceDnsSettings(adapter, &mut settings).ok()?;
        let list = |p: PWSTR| {
            if p.is_null() { Vec::new() } else { parse_server_list(&p.to_hstring().to_string_lossy()) }
        };
        let dns = FamilyDns { servers: list(settings.NameServer), profile: list(settings.ProfileNameServer) };
        FreeInterfaceDnsSettings(&mut settings);
        Ok(dns)
    }
}

fn parse_server_list(text: &str) -> Vec<IpAddr> {
    text.split([' ', ',']).filter_map(|ip| ip.parse().ok()).collect()
}

fn parse_guid(id: &str) -> Option<GUID> {
    let inner = id.strip_prefix('{')?.strip_suffix('}')?;
    let shape = inner.len() == 36
        && inner
            .bytes()
            .enumerate()
            .all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() });
    if !shape {
        return None;
    }
    u128::from_str_radix(&inner.replace('-', ""), 16).ok().map(GUID::from_u128)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_server_lists() {
        let two: Vec<IpAddr> = vec![[1, 1, 1, 1].into(), [8, 8, 8, 8].into()];
        assert_eq!(parse_server_list("1.1.1.1 8.8.8.8"), two);
        assert_eq!(parse_server_list("1.1.1.1,8.8.8.8"), two);
        assert_eq!(parse_server_list(""), Vec::<IpAddr>::new());
    }

    #[test]
    fn parses_adapter_ids() {
        assert_eq!(
            parse_guid("{0A1B2C3D-0001-0203-0405-060708090A0B}").map(|g| g.to_u128()),
            Some(0x0a1b2c3d_0001_0203_0405_060708090a0b)
        );
        for bad in
            ["", "Wi-Fi", "{0A1B2C3D-0001-0203-0405-060708090A0B", "{+A1B2C3D-0001-0203-0405-060708090A0B}"]
        {
            assert!(parse_guid(bad).is_none(), "{bad}");
        }
    }
}
