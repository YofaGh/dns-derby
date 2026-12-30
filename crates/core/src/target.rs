use std::fmt;
use std::net::IpAddr;

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Name(String),
    Ip(IpAddr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Https,
    Http,
    None,
}

/// What to test. A URL's path and query are dropped here and never leave this function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: Host,
    pub scheme: Scheme,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetError {
    Empty,
    Invalid(String),
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "Enter an address to test"),
            Self::Invalid(text) => write!(f, "\"{text}\" isn't an address, IP or web link"),
        }
    }
}

impl std::error::Error for TargetError {}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Name(name) => f.write_str(name),
            Self::Ip(ip) => ip.fmt(f),
        }
    }
}

/// Text that gives the same target again.
impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self.scheme {
            Scheme::Https => "https://",
            Scheme::Http => "http://",
            Scheme::None => "",
        })?;
        match &self.host {
            Host::Ip(IpAddr::V6(ip)) if self.scheme != Scheme::None || self.port.is_some() => {
                write!(f, "[{ip}]")
            }
            host => host.fmt(f),
        }?;
        self.port.map_or(Ok(()), |port| write!(f, ":{port}"))
    }
}

pub fn parse_target(input: &str) -> Result<Target, TargetError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(TargetError::Empty);
    }
    if let Ok(ip) = text.parse() {
        return Ok(Target { host: Host::Ip(ip), scheme: Scheme::None, port: None });
    }
    parse_url(text).ok_or_else(|| TargetError::Invalid(text.into()))
}

fn parse_url(text: &str) -> Option<Target> {
    let has_scheme = text.contains("://");
    let url = Url::parse(&if has_scheme { text.into() } else { format!("http://{text}") }).ok()?;
    let scheme = match url.scheme() {
        _ if !has_scheme => Scheme::None,
        "https" => Scheme::Https,
        "http" => Scheme::Http,
        _ => return None,
    };
    let host = match url.host()? {
        url::Host::Ipv4(ip) => Host::Ip(ip.into()),
        url::Host::Ipv6(ip) => Host::Ip(ip.into()),
        url::Host::Domain(name) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            let valid = name.len() <= 253 && name.split('.').all(|l| (1..=63).contains(&l.len()));
            Host::Name(valid.then(|| name.to_owned())?)
        }
    };
    Some(Target { host, scheme, port: url.port().or_else(|| explicit_port(text)) })
}

/// `Url::port` hides a port that is the scheme's default, so read it from the text.
fn explicit_port(text: &str) -> Option<u16> {
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let after_ipv6 = authority.rsplit(']').next()?;
    after_ipv6.rsplit_once(':')?.1.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(input: &str) -> Target {
        parse_target(input).unwrap()
    }
    #[test]
    fn its_text_gives_the_same_target() {
        for text in
            ["a.com", "a.com:443", "https://a.com:443", "http://1.2.3.4", "::1", "[::1]:80", "https://[::1]"]
        {
            assert_eq!(ok(text).to_string(), text);
            assert_eq!(ok(&ok(text).to_string()), ok(text));
        }
        assert_eq!(ok("https://a.com/private?x=1").to_string(), "https://a.com");
    }

    fn name(host: &str, scheme: Scheme, port: Option<u16>) -> Target {
        Target { host: Host::Name(host.into()), scheme, port }
    }
    fn ip(ip: &str, port: Option<u16>) -> Target {
        Target { host: Host::Ip(ip.parse().unwrap()), scheme: Scheme::None, port }
    }

    #[test]
    fn plain_host() {
        let host = "ping-eu.ds.on.epicgames.com";
        assert_eq!(ok(host), name(host, Scheme::None, None));
    }

    #[test]
    fn url_drops_path_and_query() {
        assert_eq!(ok("https://Example.com:8443/a?token=x"), name("example.com", Scheme::Https, Some(8443)));
    }

    #[test]
    fn host_with_port() {
        assert_eq!(ok("example.com:8080"), name("example.com", Scheme::None, Some(8080)));
    }

    #[test]
    fn explicit_default_port_kept() {
        assert_eq!(ok("example.com:80"), name("example.com", Scheme::None, Some(80)));
        assert_eq!(ok("https://example.com:443"), name("example.com", Scheme::Https, Some(443)));
    }

    #[test]
    fn ip_addresses() {
        assert_eq!(ok("1.2.3.4"), ip("1.2.3.4", None));
        assert_eq!(ok("[::1]:443"), ip("::1", Some(443)));
        assert_eq!(ok("::1"), ip("::1", None));
    }

    #[test]
    fn messy_paste() {
        assert_eq!(ok("  EXAMPLE.com. \n"), name("example.com", Scheme::None, None));
    }

    #[test]
    fn international() {
        assert_eq!(ok("münchen.de"), name("xn--mnchen-3ya.de", Scheme::None, None));
    }

    #[test]
    fn rejects() {
        assert_eq!(parse_target(" "), Err(TargetError::Empty));
        assert_eq!(parse_target(""), Err(TargetError::Empty));
        for bad in ["a b", "https://", "ftp://x.com", ".", "a..b"] {
            assert!(matches!(parse_target(bad), Err(TargetError::Invalid(_))), "{bad}");
        }
    }
}
