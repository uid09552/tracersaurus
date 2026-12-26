use std::net::IpAddr;

use crate::{
    AddressClass, DeliveryFailure, EventKind, WebhookAddress, WebhookEventType, WebhookPolicy,
    address_class,
};

fn list(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|e| (*e).to_owned()).collect()
}

fn policy(allowed: &[&str], private: &[&str]) -> WebhookPolicy {
    WebhookPolicy::new(&list(allowed), &list(private)).unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn req_whk_004_the_type_follows_the_event_and_what_it_supersedes() {
    use EventKind::{Planned, Released, RolledBack, Skipped};
    let of = |kind, superseded| WebhookEventType::of(kind, superseded).map(|t| t.as_str());
    assert_eq!(of(Released, None), Some("release.recorded"));
    assert_eq!(of(RolledBack, None), Some("release.rolledBack"));
    assert_eq!(of(Planned, None), None);
    assert_eq!(of(Skipped, None), None);
    for kind in [Planned, Released, Skipped, RolledBack] {
        for old in [Released, RolledBack] {
            assert_eq!(of(kind, Some(old)), Some("release.corrected"), "{kind:?}");
        }
    }
    assert_eq!(of(Released, Some(Planned)), Some("release.recorded"));
    assert_eq!(of(Planned, Some(Planned)), None);
}

#[test]
fn types_and_reasons_keep_their_wire_names() {
    for name in [
        "release.recorded",
        "release.rolledBack",
        "release.corrected",
    ] {
        assert_eq!(
            WebhookEventType::parse(name).map(|t| t.as_str()),
            Some(name)
        );
    }
    assert_eq!(WebhookEventType::parse("release.planned"), None);
    for name in [
        "status",
        "redirect",
        "timeout",
        "connectionFailed",
        "certificateNotTrusted",
        "addressNotAllowed",
        "switchedOff",
        "queueFull",
    ] {
        assert_eq!(DeliveryFailure::parse(name).map(|f| f.as_str()), Some(name));
    }
}

#[test]
fn req_whk_003_an_address_of_the_right_shape_is_taken_apart() {
    let address = WebhookAddress::parse("https://Hooks.Example.com/t/abc?x=1")
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(address.host(), "hooks.example.com");
    assert_eq!(address.port(), 443);
    assert_eq!(address.path_and_query(), "/t/abc?x=1");
    assert_eq!(address.host_and_port(), "hooks.example.com");
    let other = WebhookAddress::parse("https://relay.internal:8443?k=v")
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(other.host_and_port(), "relay.internal:8443");
    assert_eq!(other.path_and_query(), "/?k=v");
    let shown = format!("{address:?}");
    assert!(!shown.contains("abc"), "the address is a secret: {shown}");
}

#[test]
fn req_whk_003_other_shapes_are_refused() {
    let long = format!("https://hooks.example.com/{}", "a".repeat(2000));
    for bad in [
        "http://hooks.example.com/x",
        "hooks.example.com/x",
        "https:///x",
        "https://user@hooks.example.com/x",
        "https://user:pw@hooks.example.com/x",
        "https://hooks.example.com/x#f",
        "https://169.254.169.254/latest",
        "https://127.1/x",
        "https://2130706433/x",
        "https://0x7f.0x1/x",
        "https://[::1]/x",
        "https://[fd00::1]:443/x",
        "https://hooks.example.com./x",
        "https://hooks..example.com/x",
        "https://hooks.example.com:0/x",
        "https://hooks.example.com:65536/x",
        "https://hooks.example.com:/x",
        "https://hooks.example.com /x",
        "https://hooks.example.com\\@evil.example/x",
        "https://hooks%2eexample.com/x",
        "https://bücher.example/x",
        "https://hooks.example.com/a b",
        "https://hooks.example.com/x\r\ny: z",
        &long,
    ] {
        assert!(WebhookAddress::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn req_whk_003_the_allowlist_names_hosts_and_ports() {
    let policy = policy(
        &["hooks.example.com", "*.example.org", "Relay.Internal:8443"],
        &[],
    );
    for good in [
        "https://hooks.example.com/x",
        "https://hooks.example.com:443/x",
        "https://a.example.org/x",
        "https://a.b.example.org/x",
        "https://relay.internal:8443/x",
    ] {
        assert!(policy.check(good).is_ok(), "{good}");
    }
    for bad in [
        "https://hooks.example.com:8443/x",
        "https://other.example.net/x",
        "https://sub.hooks.example.com/x",
        "https://example.org/x",
        "https://evilexample.org/x",
        "https://relay.internal/x",
    ] {
        assert!(policy.check(bad).is_err(), "{bad}");
    }
}

#[test]
fn req_whk_003_webhooks_are_off_without_allowed_hosts() {
    assert!(!WebhookPolicy::default().enabled());
    assert!(policy(&["hooks.example.com"], &[]).enabled());
    assert!(
        WebhookPolicy::default()
            .check("https://hooks.example.com/x")
            .is_err()
    );
}

#[test]
fn wrong_entries_of_the_operator_are_refused() {
    for bad in [
        "",
        "*",
        "*.",
        "a.*.example.com",
        "https://hooks.example.com",
        "hooks.example.com/x",
        "10.0.0.1",
        "hooks.example.com:x",
        "hooks.example.com:0",
    ] {
        assert!(WebhookPolicy::new(&list(&[bad]), &[]).is_err(), "{bad:?}");
    }
    for bad in ["*.internal", "relay.internal:8443", "10.0.0.1", ""] {
        assert!(WebhookPolicy::new(&[], &list(&[bad])).is_err(), "{bad:?}");
    }
}

fn class(text: &str) -> AddressClass {
    let ip: IpAddr = text.parse().unwrap_or_else(|_| unreachable!("{text}"));
    address_class(ip)
}

#[test]
fn req_whk_007_resolved_addresses_are_classified() {
    use AddressClass::{Private, Public, Refused};
    for (ip, expected) in [
        ("0.0.0.0", Refused),
        ("0.255.255.255", Refused),
        ("1.0.0.0", Public),
        ("9.255.255.255", Public),
        ("10.0.0.0", Private),
        ("10.255.255.255", Private),
        ("11.0.0.0", Public),
        ("100.63.255.255", Public),
        ("100.64.0.0", Private),
        ("100.127.255.255", Private),
        ("100.128.0.0", Public),
        ("126.255.255.255", Public),
        ("127.0.0.1", Refused),
        ("127.255.255.255", Refused),
        ("169.253.255.255", Public),
        ("169.254.169.254", Refused),
        ("172.15.255.255", Public),
        ("172.16.0.0", Private),
        ("172.31.255.255", Private),
        ("172.32.0.0", Public),
        ("192.0.0.1", Refused),
        ("192.0.2.1", Refused),
        ("192.0.3.1", Public),
        ("192.168.0.1", Private),
        ("192.169.0.1", Public),
        ("198.17.255.255", Public),
        ("198.18.0.0", Refused),
        ("198.19.255.255", Refused),
        ("198.20.0.0", Public),
        ("198.51.100.7", Refused),
        ("203.0.113.7", Refused),
        ("223.255.255.255", Public),
        ("224.0.0.1", Refused),
        ("240.0.0.1", Refused),
        ("255.255.255.255", Refused),
        ("::", Refused),
        ("::1", Refused),
        ("::7f00:1", Refused),
        ("::ffff:127.0.0.1", Refused),
        ("::ffff:10.0.0.5", Private),
        ("::ffff:93.184.216.34", Public),
        ("64:ff9b::7f00:1", Refused),
        ("100::1", Refused),
        ("2001::1", Refused),
        ("2001:1ff:ffff::1", Refused),
        ("2001:200::1", Public),
        ("2001:db8::1", Refused),
        ("2002:7f00:1::", Refused),
        ("2606:4700::1111", Public),
        ("3fff:ffff::1", Public),
        ("4000::1", Refused),
        ("fc00::1", Private),
        ("fdff::1", Private),
        ("fd00:ec2::254", Refused),
        ("fe80::1", Refused),
        ("ff02::1", Refused),
    ] {
        assert_eq!(class(ip), expected, "{ip}");
    }
}

#[test]
fn req_whk_007_a_private_address_needs_the_host_listed_as_private() {
    let policy = policy(
        &["relay.internal", "hooks.example.com"],
        &["Relay.Internal"],
    );
    let may = |host: &str, ip: &str| {
        policy.may_connect(host, ip.parse().unwrap_or_else(|_| unreachable!("{ip}")))
    };
    assert!(may("relay.internal", "10.0.0.5"));
    assert!(!may("hooks.example.com", "10.0.0.5"));
    assert!(may("hooks.example.com", "93.184.216.34"));
    assert!(!may("relay.internal", "127.0.0.1"));
    assert!(!may("relay.internal", "fd00:ec2::254"));
}
