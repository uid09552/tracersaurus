//! The glossary tables are the oracle (REQ-VER-001 to 003): the tests read
//! `docs/requirements/00-glossary.md` and check every row.

use std::cmp::Ordering;

use super::*;

fn glossary() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/requirements/00-glossary.md"
    );
    std::fs::read_to_string(path).unwrap_or_else(|e| unreachable!("glossary: {e}"))
}

/// The cells of the table rows whose first cell is a number, between `from` and the next `###`.
fn rows(text: &str, from: &str) -> Vec<Vec<String>> {
    let start = text
        .find(from)
        .unwrap_or_else(|| unreachable!("section {from}"));
    text[start + from.len()..]
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .filter(|l| {
            l.starts_with("| ")
                && l.split('|')
                    .nth(1)
                    .is_some_and(|c| c.trim().parse::<u32>().is_ok())
        })
        .map(|l| {
            l.trim_matches('|')
                .split('|')
                .map(|c| c.trim().trim_matches('`').to_owned())
                .collect()
        })
        .collect()
}

fn symbol(o: Ordering) -> &'static str {
    match o {
        Ordering::Less => "<",
        Ordering::Equal => "=",
        Ordering::Greater => ">",
    }
}

#[test]
fn the_version_case_table_holds() {
    let text = glossary();
    let cases = rows(&text, "### Version cases");
    assert!(cases.len() >= 15, "found {} cases", cases.len());
    for c in cases {
        let (a, b) = (c[1].as_str(), c[2].as_str());
        assert_eq!(symbol(compare_order(a, b)), c[3], "order of {a} and {b}");
        assert_eq!(
            symbol(compare_total(a, b)),
            c[4],
            "total order of {a} and {b}"
        );
        assert_eq!(a == b, c[5] == "yes", "identity of {a} and {b}");
    }
}

#[test]
fn the_latest_version_table_holds() {
    let text = glossary();
    let cases = rows(&text, "### Latest version");
    assert_eq!(cases.len(), 5);
    for c in cases {
        let versions: Vec<&str> = c[1]
            .split(',')
            .map(|v| v.trim().trim_matches('`'))
            .collect();
        assert_eq!(
            latest_version(&versions),
            Some(c[2].as_str()),
            "{versions:?}"
        );
    }
    assert_eq!(latest_version(&[]), None);
}

#[test]
fn unparseable_versions_come_last_in_both_directions() {
    let mut up = vec!["nightly", "1.10.0", "main", "1.9.0", "1.10.0-rc.1"];
    sort_versions(&mut up, false);
    assert_eq!(up, ["1.9.0", "1.10.0-rc.1", "1.10.0", "main", "nightly"]);
    sort_versions(&mut up, true);
    assert_eq!(up, ["1.10.0", "1.10.0-rc.1", "1.9.0", "nightly", "main"]);
}

#[test]
fn the_stored_key_sorts_like_the_comparison() {
    let versions = [
        "1",
        "1.0",
        "1.2",
        "1.2.0",
        "v1.2.0",
        "V1.2.0",
        "1.2.3",
        "1.2.3.4",
        "1.9.0",
        "1.10.0",
        "1.10.0-rc.1",
        "1.10.0-rc",
        "1.10.0-rc1",
        "1.10.0-1",
        "1.10.0-alpha.beta",
        "1.10.0+b7",
        "2.0.0-RC.1",
        "2.0.0-rc.1",
        "01",
        "1.02",
        "main",
        "nightly",
        "v",
        "1..2",
        "1.2.0-",
        "999999999999999999999.0",
        "2026.2.15",
        "2026.12.01",
        "2026.12.1",
        "20261201",
    ];
    for a in versions {
        for b in versions {
            let (ka, kb) = (sort_key(a), sort_key(b));
            let by_key = (!ka.parseable, &ka.key).cmp(&(!kb.parseable, &kb.key));
            let by_rule = match (ka.parseable, kb.parseable) {
                (true, true) | (false, false) => compare_total(a, b),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
            };
            assert_eq!(by_key, by_rule, "{a} against {b}");
        }
    }
}
