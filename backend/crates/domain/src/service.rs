//! Service rules (REQ-SVC-001, REQ-SVC-004): tags and the service purl. The same
//! limits as the contract and the database constraints.
//!
//! Full purl normalization (REQ-PURL-001) waits for the purl library of T6.1; until
//! then a service purl is checked for its shape and for carrying no version.

use std::collections::BTreeMap;

use crate::FieldProblem;

const TAGS_MAX: usize = 50;
const KEY_MAX: usize = 63;
const VALUE_MAX: usize = 256;
const PURL_MAX: usize = 1000;

fn key_ok(key: &str) -> bool {
    let mut chars = key.chars();
    let first = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    first
        && key.len() <= KEY_MAX
        && chars.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '/' | '-')
        })
}

/// At most 50 tags, lowercase keys of 1 to 63 characters, values up to 256 characters.
pub fn check_tags(pointer: &str, tags: &BTreeMap<String, String>) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if tags.len() > TAGS_MAX {
        problems.push(FieldProblem::new(pointer, "at most 50 tags"));
    }
    for (key, value) in tags {
        if !key_ok(key) {
            problems.push(FieldProblem::new(
                format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1")),
                "key must be lowercase letters, digits and . _ / -, 1 to 63 characters",
            ));
        } else if value.chars().count() > VALUE_MAX {
            problems.push(FieldProblem::new(
                format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1")),
                "value must be at most 256 characters",
            ));
        }
    }
    problems
}

/// A purl without version, qualifiers or subpath: `pkg:<type>/<rest>`.
pub fn check_purl(pointer: &str, purl: &str) -> Option<FieldProblem> {
    let type_ok = purl.strip_prefix("pkg:").is_some_and(|rest| {
        rest.split_once('/').is_some_and(|(kind, _)| {
            kind.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && kind.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '+' | '-')
                })
        })
    });
    if !type_ok || purl.chars().count() > PURL_MAX {
        return Some(FieldProblem::new(
            pointer,
            "must be a purl: pkg:<type>/<name>",
        ));
    }
    purl.contains(['@', '?', '#'])
        .then(|| FieldProblem::new(pointer, "must not carry a version, qualifiers or a subpath"))
}
