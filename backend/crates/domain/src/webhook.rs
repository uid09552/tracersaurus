//! Rules of webhooks (docs/designs/webhooks.md): the event types, the shape of
//! an address, the hosts the operator allows and the resolved addresses the
//! server may connect to.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

use crate::EventKind;

/// Longest address, in characters.
const URL_MAX: usize = 2000;
const HOST_MAX: usize = 253;
const LABEL_MAX: usize = 63;
const HTTPS_PORT: u16 = 443;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookEventType {
    Recorded,
    RolledBack,
    Corrected,
}

impl WebhookEventType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recorded => "release.recorded",
            Self::RolledBack => "release.rolledBack",
            Self::Corrected => "release.corrected",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "release.recorded" => Some(Self::Recorded),
            "release.rolledBack" => Some(Self::RolledBack),
            "release.corrected" => Some(Self::Corrected),
            _ => None,
        }
    }

    /// What a new stage event of `kind` is told as, where `superseded` is the
    /// kind of the event it replaces. `None`: nothing is sent.
    pub fn of(kind: EventKind, superseded: Option<EventKind>) -> Option<Self> {
        if matches!(
            superseded,
            Some(EventKind::Released | EventKind::RolledBack)
        ) {
            return Some(Self::Corrected);
        }
        match kind {
            EventKind::Released => Some(Self::Recorded),
            EventKind::RolledBack => Some(Self::RolledBack),
            EventKind::Planned | EventKind::Skipped => None,
        }
    }
}

/// Why a delivery failed, or why the last attempt did. Never more than this:
/// the receiver's answer is thrown away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryFailure {
    Status,
    Redirect,
    Timeout,
    ConnectionFailed,
    CertificateNotTrusted,
    AddressNotAllowed,
    SwitchedOff,
    QueueFull,
}

impl DeliveryFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Redirect => "redirect",
            Self::Timeout => "timeout",
            Self::ConnectionFailed => "connectionFailed",
            Self::CertificateNotTrusted => "certificateNotTrusted",
            Self::AddressNotAllowed => "addressNotAllowed",
            Self::SwitchedOff => "switchedOff",
            Self::QueueFull => "queueFull",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Status,
            Self::Redirect,
            Self::Timeout,
            Self::ConnectionFailed,
            Self::CertificateNotTrusted,
            Self::AddressNotAllowed,
            Self::SwitchedOff,
            Self::QueueFull,
        ]
        .into_iter()
        .find(|failure| failure.as_str() == text)
    }
}

/// A host name in lower case, or why it is not one. IP addresses in any
/// notation a resolver understands are refused.
fn host_name(text: &str) -> Result<String, &'static str> {
    const NOT_A_HOST: &str = "the host is not a valid host name";
    let host = text.to_ascii_lowercase();
    if host.is_empty() || host.len() > HOST_MAX {
        return Err(NOT_A_HOST);
    }
    let label_ok = |label: &str| {
        (1..=LABEL_MAX).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    };
    if !host.split('.').all(label_ok) {
        return Err(NOT_A_HOST);
    }
    // `127.1`, `2130706433` and `0x7f.1` are addresses to a resolver.
    let last = host.rsplit('.').next().unwrap_or_default();
    if last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x") {
        return Err("must name a host, not an IP address");
    }
    Ok(host)
}

fn port_number(text: &str) -> Result<u16, &'static str> {
    const NOT_A_PORT: &str = "the port is not a number from 1 to 65535";
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(NOT_A_PORT);
    }
    match text.parse() {
        Ok(0) | Err(_) => Err(NOT_A_PORT),
        Ok(port) => Ok(port),
    }
}

/// An `https` address taken apart. The sender connects to exactly these parts,
/// so there is no second reading of the text. The path can hold a token: the
/// whole address is a secret and `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookAddress {
    url: String,
    host: String,
    port: u16,
    path_and_query: String,
}

impl fmt::Debug for WebhookAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WebhookAddress({})", self.host_and_port())
    }
}

impl WebhookAddress {
    /// The message never repeats the address.
    pub fn parse(url: &str) -> Result<Self, &'static str> {
        if url.chars().count() > URL_MAX {
            return Err("at most 2000 characters");
        }
        if !url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
            return Err("must be printable ASCII without spaces or backslashes");
        }
        let rest = match url.split_at_checked("https://".len()) {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https://") => rest,
            _ => return Err("must be an https:// address"),
        };
        if url.contains('#') {
            return Err("must not have a fragment");
        }
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at_checked(end).ok_or("not an address")?;
        if authority.contains('@') {
            return Err("must not have user info");
        }
        if authority.contains(['[', ']']) {
            return Err("must name a host, not an IP address");
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port_number(port)?),
            None => (authority, HTTPS_PORT),
        };
        let path_and_query = if tail.starts_with('/') {
            tail.to_owned()
        } else {
            format!("/{tail}")
        };
        Ok(Self {
            url: url.to_owned(),
            host: host_name(host)?,
            port,
            path_and_query,
        })
    }

    /// The address as it was written. A secret.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// In lower case.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn path_and_query(&self) -> &str {
        &self.path_and_query
    }

    /// What answers show: the host, and the port unless it is 443.
    pub fn host_and_port(&self) -> String {
        if self.port == HTTPS_PORT {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// One entry of `webhook_allowed_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HostPattern {
    /// `*.`: one or more labels in front of `host`.
    wildcard: bool,
    host: String,
    port: u16,
}

impl HostPattern {
    fn parse(entry: &str) -> Result<Self, &'static str> {
        let (wildcard, rest) = match entry.strip_prefix("*.") {
            Some(rest) => (true, rest),
            None => (false, entry),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) => (host, port_number(port)?),
            None => (rest, HTTPS_PORT),
        };
        Ok(Self {
            wildcard,
            host: host_name(host)?,
            port,
        })
    }

    fn matches(&self, host: &str, port: u16) -> bool {
        let named = if self.wildcard {
            host.strip_suffix(&self.host)
                .is_some_and(|front| front.len() > 1 && front.ends_with('.'))
        } else {
            host == self.host
        };
        named && port == self.port
    }
}

/// What the operator allows. Without allowed hosts webhooks are off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebhookPolicy {
    allowed: Vec<HostPattern>,
    /// Hosts whose addresses may be private.
    private: Vec<String>,
}

impl WebhookPolicy {
    /// The error names the first entry that is not valid.
    pub fn new(allowed: &[String], private: &[String]) -> Result<Self, String> {
        let allowed = allowed
            .iter()
            .map(|entry| {
                HostPattern::parse(entry).map_err(|why| format!("allowed host {entry:?}: {why}"))
            })
            .collect::<Result<_, _>>()?;
        let private = private
            .iter()
            .map(|entry| host_name(entry).map_err(|why| format!("private host {entry:?}: {why}")))
            .collect::<Result<_, _>>()?;
        Ok(Self { allowed, private })
    }

    pub fn enabled(&self) -> bool {
        !self.allowed.is_empty()
    }

    /// The shape and the allowlist. The message says neither the address nor
    /// which hosts are allowed.
    pub fn check(&self, url: &str) -> Result<WebhookAddress, &'static str> {
        let address = WebhookAddress::parse(url)?;
        if self
            .allowed
            .iter()
            .any(|p| p.matches(address.host(), address.port()))
        {
            Ok(address)
        } else {
            Err("the host is not allowed")
        }
    }

    /// Whether the server may connect to `ip`, found by resolving `host`.
    pub fn may_connect(&self, host: &str, ip: IpAddr) -> bool {
        match address_class(ip) {
            AddressClass::Public => true,
            AddressClass::Private => self.private.iter().any(|p| p.eq_ignore_ascii_case(host)),
            AddressClass::Refused => false,
        }
    }
}

/// What a resolved address is to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressClass {
    Public,
    /// Only for hosts the operator listed as private.
    Private,
    Refused,
}

fn class_of_v4(ip: Ipv4Addr) -> AddressClass {
    let [a, b, c, _] = ip.octets();
    let refused = matches!(a, 0 | 127 | 224..=255)
        || (a == 169 && b == 254)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113);
    let private = a == 10
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 100 && (64..=127).contains(&b));
    if refused {
        AddressClass::Refused
    } else if private {
        AddressClass::Private
    } else {
        AddressClass::Public
    }
}

fn class_of_v6(ip: Ipv6Addr) -> AddressClass {
    // IPv4 written as IPv6 reaches the IPv4 address.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return class_of_v4(v4);
    }
    // The metadata service of a cloud, inside the private range.
    if ip == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254) {
        return AddressClass::Refused;
    }
    let [first, second, ..] = ip.segments();
    if first & 0xfe00 == 0xfc00 {
        return AddressClass::Private;
    }
    let global = first & 0xe000 == 0x2000;
    let special = (first == 0x2001 && (second < 0x0200 || second == 0x0db8)) || first == 0x2002;
    if global && !special {
        AddressClass::Public
    } else {
        AddressClass::Refused
    }
}

pub fn address_class(ip: IpAddr) -> AddressClass {
    match ip {
        IpAddr::V4(ip) => class_of_v4(ip),
        IpAddr::V6(ip) => class_of_v6(ip),
    }
}
