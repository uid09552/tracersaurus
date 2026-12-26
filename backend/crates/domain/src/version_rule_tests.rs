//! The version rule of a service (REQ-SVC-008, REQ-VER-012).

use crate::{VersionRule, VersionRuleError};

fn pattern(text: &str) -> VersionRule {
    VersionRule::pattern(text).unwrap_or_else(|e| unreachable!("{text}: {e}"))
}

#[test]
fn semver_is_the_strict_form_of_semver_2() {
    let rule = VersionRule::SemVer;
    for ok in ["0.0.0", "1.2.3", "1.2.3-rc.1+build.5", "1.0.0-alpha"] {
        assert!(rule.allows(ok), "{ok}");
    }
    for no in [
        "v1.2.3",
        "1.2",
        "01.2.3",
        "1.2.3-",
        "1.2.3 ",
        "x1.2.3",
        "\u{661}.2.3",
        "1\u{662}.2.3",
    ] {
        assert!(!rule.allows(no), "{no}");
    }
}

#[test]
fn a_pattern_must_match_the_whole_version() {
    let rule = pattern(r"2027\.[0-9]+");
    assert!(rule.allows("2027.4"));
    for no in ["2027.4a", "x2027.4", "2026.4", ""] {
        assert!(!rule.allows(no), "{no}");
    }
    assert!(pattern(r"\d{4}\.\d+").allows("2027.4"));
    // Alternatives stay inside the anchors.
    let either = pattern("a|b");
    assert!(either.allows("b") && !either.allows("ab") && !either.allows("zzzb"));
}

#[test]
fn a_pattern_that_could_escape_the_anchors_or_cost_too_much_is_refused() {
    let long = "a".repeat(201);
    for bad in [
        "(",
        "a)|(?:b",
        "(?x)a # comment",
        "",
        long.as_str(),
        r"\w{1000}",
        "(a)\\1",
        "(?=a)",
        "(?i)a",
        "a(?i:b)",
        "(?mi)a",
    ] {
        assert_eq!(VersionRule::pattern(bad), Err(VersionRuleError), "{bad}");
    }
    assert!(VersionRule::pattern(&"a".repeat(200)).is_ok());
    // Only a flag group is one: these are literal text.
    for ok in [r"\(?i", "[(?i)]", "(?:ai)", r"[\](?i]", "(?-s)i"] {
        assert!(VersionRule::pattern(ok).is_ok(), "{ok}");
    }
    // Nesting beyond the parser's limit.
    let deep = format!("{}a{}", "(".repeat(99), ")".repeat(99));
    assert!(VersionRule::pattern(&"(".repeat(200)).is_err());
    let _ = VersionRule::pattern(&deep);
}

#[test]
fn a_refusal_names_the_rule() {
    assert_eq!(
        VersionRule::SemVer.requirement(),
        "must be a SemVer 2.0.0 version"
    );
    assert_eq!(
        pattern("v[0-9]+").requirement(),
        "must match the service's pattern ^v[0-9]+$"
    );
}

#[test]
fn a_rule_is_read_from_its_format_and_pattern() {
    assert_eq!(VersionRule::parse("none", None), Ok(None));
    assert_eq!(
        VersionRule::parse("semver", None),
        Ok(Some(VersionRule::SemVer))
    );
    assert_eq!(
        VersionRule::parse("regex", Some("v[0-9]+")),
        Ok(Some(pattern("v[0-9]+")))
    );
    for (format, text, field) in [
        ("calver", None, "format"),
        ("", None, "format"),
        ("regex", None, "pattern"),
        ("regex", Some("("), "pattern"),
        ("semver", Some("v.*"), "pattern"),
        ("none", Some("v.*"), "pattern"),
    ] {
        let refused = VersionRule::parse(format, text).map_err(|p| p.pointer);
        assert_eq!(refused, Err(format!("/{field}")), "{format} {text:?}");
    }
}

#[test]
fn a_rule_says_its_format_and_pattern() {
    assert_eq!(VersionRule::SemVer.format(), "semver");
    assert_eq!(VersionRule::SemVer.text(), None);
    assert_eq!(pattern("v.*").format(), "regex");
    assert_eq!(pattern("v.*").text(), Some("v.*"));
}
