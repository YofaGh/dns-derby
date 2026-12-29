use std::net::IpAddr;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Adapter {
    /// The adapter's GUID, with braces.
    pub id: String,
    pub name: String,
    pub index: u32,
    pub is_tunnel: bool,
}

/// Manually set DNS servers for IPv4 or IPv6. Both lists empty means automatic.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyDns {
    pub servers: Vec<IpAddr>,
    /// Set for the current network only, as Windows 11's Settings app does.
    pub profile: Vec<IpAddr>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsState {
    pub v4: FamilyDns,
    pub v6: FamilyDns,
}
