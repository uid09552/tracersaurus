//! The case tables of the glossary, section 4, as the oracle (T6.1).

use crate::{Purl, fallback_key, package_identity};

/// (input, normalized, key); the key is `None` when it equals the normalized purl.
const ACCEPTED: &[(&str, &str, Option<&str>)] = &[
    (
        "pkg:PYPI/Django_package@1.11.1.dev1",
        "pkg:pypi/django-package@1.11.1.dev1",
        None,
    ),
    (
        "pkg:pypi/My.PyPI_.--._Package@1.11.1.dev1",
        "pkg:pypi/my-pypi-package@1.11.1.dev1",
        None,
    ),
    (
        "pkg:npm/@babel/core#/googleapis/api/annotations/",
        "pkg:npm/%40babel/core#googleapis/api/annotations",
        None,
    ),
    (
        "pkg:npm/core@2.0.1#/googleapis/api/annotations/",
        "pkg:npm/core@2.0.1#googleapis/api/annotations",
        None,
    ),
    (
        "pkg:npm/mypackage@12.4.5?vcs_url=git://host.com/path/to/repo.git%404345abcd34343",
        "pkg:npm/mypackage@12.4.5?vcs_url=git:%2F%2Fhost.com%2Fpath%2Fto%2Frepo.git%404345abcd34343",
        Some("pkg:npm/mypackage@12.4.5"),
    ),
    ("pkg://npm/lodash@4.17.21", "pkg:npm/lodash@4.17.21", None),
    ("pkg:npm/Lodash@4.17.21", "pkg:npm/Lodash@4.17.21", None),
    (
        "pkg:npm/lodash@4.17.21-RC",
        "pkg:npm/lodash@4.17.21-RC",
        None,
    ),
    (
        "pkg:maven/org.Apache.Commons/Commons-Lang3@3.12.0",
        "pkg:maven/org.Apache.Commons/Commons-Lang3@3.12.0",
        None,
    ),
    (
        "pkg:github/Package-URL/Purl-Spec@v1.0",
        "pkg:github/package-url/purl-spec@v1.0",
        None,
    ),
    (
        "pkg:golang/GitHub.com/Sirupsen/Logrus@v1.9.0",
        "pkg:golang/github.com/Sirupsen/Logrus@v1.9.0",
        None,
    ),
    (
        "pkg:nuget/Newtonsoft.Json@13.0.1",
        "pkg:nuget/Newtonsoft.Json@13.0.1",
        None,
    ),
    (
        "pkg:deb/Debian/CURL@7.50.3-1?distro=jessie&arch=i386",
        "pkg:deb/debian/curl@7.50.3-1?arch=i386&distro=jessie",
        Some("pkg:deb/debian/curl@7.50.3-1"),
    ),
    (
        "pkg:npm/foo@1.0.0?Arch=x86&empty=",
        "pkg:npm/foo@1.0.0?arch=x86",
        Some("pkg:npm/foo@1.0.0"),
    ),
    (
        "pkg:generic/openssl@1.1.0g?download_url=https://openssl.org/source/openssl-1.1.0g.tar.gz",
        "pkg:generic/openssl@1.1.0g?download_url=https:%2F%2Fopenssl.org%2Fsource%2Fopenssl-1.1.0g.tar.gz",
        Some("pkg:generic/openssl@1.1.0g"),
    ),
    (
        "pkg:npm/lodash@4.17.21?package-id=abc",
        "pkg:npm/lodash@4.17.21?package-id=abc",
        Some("pkg:npm/lodash@4.17.21"),
    ),
    (
        "pkg:npm/%2540scope%2fx@1.0.0",
        "pkg:npm/%2540scope%2Fx@1.0.0",
        None,
    ),
    (
        "pkg:generic/foo@1.0.0+build.7",
        "pkg:generic/foo@1.0.0%2Bbuild.7",
        None,
    ),
    (
        "pkg:generic/my%20tool@1.0",
        "pkg:generic/my%20tool@1.0",
        None,
    ),
];

#[test]
fn accepted_cases_normalize_to_the_oracle() {
    for (input, normalized, key) in ACCEPTED {
        let result = Purl::normalize(input);
        assert!(result.is_ok(), "{input} should be accepted: {result:?}");
        if let Ok(purl) = result {
            assert_eq!(purl.as_str(), *normalized, "normalized {input}");
            assert_eq!(purl.key(), key.unwrap_or(normalized), "key of {input}");
        }
    }
}

#[test]
fn normalizing_twice_changes_nothing() {
    for (input, _, _) in ACCEPTED {
        let once = Purl::normalize(input).map(|p| p.as_str().to_string());
        let twice = once
            .as_ref()
            .ok()
            .map(|s| Purl::normalize(s).map(|p| p.as_str().to_string()));
        assert_eq!(
            twice.as_ref().map(|t| t.as_ref().ok()),
            Some(once.as_ref().ok()),
            "{input}"
        );
    }
}

#[test]
fn rejected_cases_are_not_repaired() {
    let long = format!("pkg:generic/{}@1", "a".repeat(1000));
    let rejected = [
        "pkg:pypi/team/requests@2.31.0",
        "pkg:nuget/acme/Newtonsoft.Json@13.0.1",
        "pkg:golang/mux@v1.8.0",
        "pkg:maven/commons-lang3@3.12.0",
        "pkg:npm/foo@1.0#a/../b",
        "pkg:maven/org.apache//commons@1.0",
        "pkg:lodash",
        "pkg:npm/foo%zz@1.0",
        "pkg:npm/foo%00@1.0",
        "pkg:npm/foo@1.0?Arch=x86&arch=arm",
        long.as_str(),
        "",
        "npm/lodash@1.0.0",
        "pkg:",
        "pkg:npm/",
    ];
    for input in rejected {
        assert!(
            Purl::normalize(input).is_err(),
            "{input} should be rejected"
        );
    }
}

#[test]
fn a_purl_of_exactly_1000_characters_is_kept() {
    let name = "a".repeat(1000 - "pkg:generic/@1".len());
    let input = format!("pkg:generic/{name}@1");
    assert_eq!(input.len(), 1000);
    assert!(Purl::normalize(&input).is_ok());
}

#[test]
fn the_fallback_key_encodes_each_part() {
    assert_eq!(
        fallback_key("library", "left-pad", "1.3.0"),
        "nopurl:library/left-pad@1.3.0"
    );
    assert_eq!(
        fallback_key("library", "a/b", "1@2"),
        "nopurl:library/a%2Fb@1%402"
    );
    assert_eq!(
        fallback_key("library", "requests", "2.31.0"),
        "nopurl:library/requests@2.31.0"
    );
}

#[test]
fn hostile_input_is_bounded() {
    let big = format!("pkg:npm/{}", "%41".repeat(100_000));
    assert!(Purl::normalize(&big).is_err());
    let many = format!("pkg:npm/x@1?{}", "a=b&".repeat(50_000));
    assert!(Purl::normalize(&many).is_err());
}

#[test]
fn a_package_with_a_purl_is_keyed_by_the_purl_without_qualifiers() {
    let id = package_identity(
        Some("pkg:npm/lodash@4.17.21?package-id=abc"),
        "library",
        "lodash",
        "4.17.21",
    );
    assert_eq!(id.key, "pkg:npm/lodash@4.17.21");
    assert_eq!(id.purl.as_deref(), Some("pkg:npm/lodash@4.17.21"));
    assert!(!id.purl_missing);
    assert_eq!(
        (
            id.kind.as_str(),
            id.namespace.as_deref(),
            id.name.as_str(),
            id.version.as_str()
        ),
        ("npm", None, "lodash", "4.17.21")
    );
}

#[test]
fn the_parts_come_from_the_purl() {
    let id = package_identity(
        Some("pkg:maven/org.apache/commons-lang3@3.12.0"),
        "library",
        "x",
        "9",
    );
    assert_eq!(id.namespace.as_deref(), Some("org.apache"));
    assert_eq!(id.name, "commons-lang3");
    assert_eq!(id.version, "3.12.0");
}

#[test]
fn a_component_without_a_purl_gets_the_fallback_key() {
    let id = package_identity(None, "library", "left-pad", "1.3.0");
    assert_eq!(id.key, "nopurl:library/left-pad@1.3.0");
    assert_eq!(id.purl, None);
    assert!(id.purl_missing);
    assert_eq!(id.kind, "library");
}

#[test]
fn a_rejected_purl_falls_back_and_the_rest_goes_on() {
    let id = package_identity(
        Some("pkg:pypi/team/requests@2.31.0"),
        "library",
        "requests",
        "2.31.0",
    );
    assert_eq!(id.key, "nopurl:library/requests@2.31.0");
    assert!(id.purl_missing);
}
