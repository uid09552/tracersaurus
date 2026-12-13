use std::collections::BTreeMap;

use crate::{check_purl, check_tags};

fn tags(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn valid_tags_pass() {
    assert!(check_tags("/tags", &tags(&[("team", "checkout"), ("a.b/c-d_e", "")])).is_empty());
}

#[test]
fn a_key_must_be_lowercase_and_in_the_pattern() {
    for key in ["Team", "", "-x", "a b", &"k".repeat(64)] {
        let problems = check_tags("/tags", &tags(&[(key, "v")]));
        assert_eq!(problems.len(), 1, "{key:?}");
    }
    assert!(check_tags("/tags", &tags(&[(&"k".repeat(63), "v")])).is_empty());
}

#[test]
fn a_value_has_at_most_256_characters() {
    assert!(check_tags("/tags", &tags(&[("k", &"ä".repeat(256))])).is_empty());
    assert_eq!(
        check_tags("/tags", &tags(&[("k", &"v".repeat(257))])).len(),
        1
    );
}

#[test]
fn there_are_at_most_50_tags() {
    let many: BTreeMap<String, String> =
        (0..51).map(|i| (format!("k{i}"), String::new())).collect();
    assert_eq!(check_tags("/tags", &many).len(), 1);
    let fifty: BTreeMap<String, String> =
        (0..50).map(|i| (format!("k{i}"), String::new())).collect();
    assert!(check_tags("/tags", &fifty).is_empty());
}

#[test]
fn a_purl_has_the_shape_and_no_version() {
    assert!(check_purl("/purl", "pkg:generic/acme/orders").is_none());
    assert!(check_purl("/purl", "pkg:generic/acme/orders@1.0.0").is_some());
    assert!(check_purl("/purl", "pkg:generic/acme/orders?a=b").is_some());
    assert!(check_purl("/purl", "pkg:generic/acme/orders#sub").is_some());
    assert!(check_purl("/purl", "http://x").is_some());
    assert!(check_purl("/purl", "pkg:Generic/x").is_some());
    assert!(check_purl("/purl", &format!("pkg:generic/{}", "a".repeat(1000))).is_some());
}
