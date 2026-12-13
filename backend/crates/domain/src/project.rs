//! Project rules (REQ-PROJ-001 to 004): names, descriptions, labels and the
//! stages a project starts with. The same limits as the contract and the
//! database constraints; the application checks first so a client gets every
//! field problem at once (422), the database is the last line of defence.

use std::collections::HashSet;

/// A rule a field breaks. `pointer` is a JSON Pointer into the request body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldProblem {
    pub pointer: String,
    pub message: String,
}

impl FieldProblem {
    pub(crate) fn new(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }
}

const NAME_MAX: usize = 120;
const DESCRIPTION_MAX: usize = 2000;
const LABELS_MAX: usize = 20;
const LABEL_MAX: usize = 63;
const STAGES_MAX: usize = 20;

/// The stages of a project that is created without any.
const DEFAULT_STAGES: [&str; 3] = ["dev", "qa", "prod"];

/// 1 to 120 characters, no whitespace at either end.
pub fn check_name(pointer: &str, name: &str) -> Option<FieldProblem> {
    let length = name.chars().count();
    if !(1..=NAME_MAX).contains(&length) {
        return Some(FieldProblem::new(pointer, "must be 1 to 120 characters"));
    }
    if name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace) {
        return Some(FieldProblem::new(
            pointer,
            "must not start or end with whitespace",
        ));
    }
    None
}

pub fn check_description(pointer: &str, description: &str) -> Option<FieldProblem> {
    (description.chars().count() > DESCRIPTION_MAX)
        .then(|| FieldProblem::new(pointer, "must be at most 2000 characters"))
}

fn label_ok(label: &str) -> bool {
    let mut chars = label.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    first_ok
        && label.len() <= LABEL_MAX
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// At most 20 labels, each `[a-z0-9][a-z0-9._-]{0,62}`, none twice.
pub fn check_labels(pointer: &str, labels: &[String]) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if labels.len() > LABELS_MAX {
        problems.push(FieldProblem::new(pointer, "at most 20 labels"));
    }
    if labels.iter().collect::<HashSet<_>>().len() != labels.len() {
        problems.push(FieldProblem::new(pointer, "labels must be unique"));
    }
    for (index, label) in labels.iter().enumerate() {
        if !label_ok(label) {
            problems.push(FieldProblem::new(
                format!("{pointer}/{index}"),
                "a label is lowercase letters, digits, '.', '_' or '-', at most 63 characters",
            ));
        }
    }
    problems
}

/// The stage names a new project gets: the given ones in order (1 to 20, valid
/// names, unique without regard to case), or `dev`, `qa`, `prod`.
pub fn stage_names(given: Option<&[String]>) -> Result<Vec<String>, Vec<FieldProblem>> {
    let Some(given) = given else {
        return Ok(DEFAULT_STAGES.iter().map(|s| (*s).to_owned()).collect());
    };
    let mut problems = Vec::new();
    if given.is_empty() || given.len() > STAGES_MAX {
        problems.push(FieldProblem::new("/stages", "1 to 20 stages"));
    }
    let lowered: HashSet<String> = given.iter().map(|s| s.to_lowercase()).collect();
    if lowered.len() != given.len() {
        problems.push(FieldProblem::new("/stages", "stage names must be unique"));
    }
    for (index, name) in given.iter().enumerate() {
        if let Some(problem) = check_name(&format!("/stages/{index}"), name) {
            problems.push(problem);
        }
    }
    if problems.is_empty() {
        Ok(given.to_vec())
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointers(problems: &[FieldProblem]) -> Vec<&str> {
        problems.iter().map(|p| p.pointer.as_str()).collect()
    }

    #[test]
    fn a_plain_name_is_accepted() {
        assert_eq!(check_name("/name", "Payments"), None);
        assert_eq!(check_name("/name", "a"), None);
        assert_eq!(check_name("/name", "two words"), None);
        assert_eq!(check_name("/name", &"x".repeat(120)), None);
    }

    #[test]
    fn names_with_edge_whitespace_or_wrong_length_are_rejected() {
        for bad in ["", " lead", "trail ", "\tx", "x\n", &"x".repeat(121)] {
            assert!(check_name("/name", bad).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn labels_follow_the_label_rule() {
        let ok = vec![
            "payments".to_owned(),
            "web".to_owned(),
            "a.b_c-d".to_owned(),
        ];
        assert!(check_labels("/labels", &ok).is_empty());
        for bad in [
            "Payments!",
            "Payments",
            "-x",
            ".x",
            "",
            "has space",
            &"a".repeat(64),
        ] {
            let problems = check_labels("/labels", &[bad.to_owned()]);
            assert_eq!(pointers(&problems), ["/labels/0"], "{bad:?}");
        }
    }

    #[test]
    fn at_most_twenty_unique_labels() {
        let twenty: Vec<String> = (0..20).map(|i| format!("l{i}")).collect();
        assert!(check_labels("/labels", &twenty).is_empty());
        let twenty_one: Vec<String> = (0..21).map(|i| format!("l{i}")).collect();
        assert_eq!(pointers(&check_labels("/labels", &twenty_one)), ["/labels"]);
        let twice = vec!["web".to_owned(), "web".to_owned()];
        assert_eq!(pointers(&check_labels("/labels", &twice)), ["/labels"]);
    }

    #[test]
    fn no_stages_means_dev_qa_prod() {
        assert_eq!(
            stage_names(None),
            Ok(vec!["dev".to_owned(), "qa".to_owned(), "prod".to_owned()])
        );
    }

    #[test]
    fn given_stages_keep_their_order() {
        let given = vec!["int".to_owned(), "alpha".to_owned(), "live".to_owned()];
        assert_eq!(stage_names(Some(&given)), Ok(given.clone()));
    }

    #[test]
    fn stages_must_be_one_to_twenty_and_unique() {
        let none: Vec<String> = vec![];
        assert_eq!(
            pointers(&stage_names(Some(&none)).unwrap_err()),
            ["/stages"]
        );
        let many: Vec<String> = (0..21).map(|i| format!("s{i}")).collect();
        assert_eq!(
            pointers(&stage_names(Some(&many)).unwrap_err()),
            ["/stages"]
        );
        let twice = vec!["qa".to_owned(), "qa".to_owned()];
        assert_eq!(
            pointers(&stage_names(Some(&twice)).unwrap_err()),
            ["/stages"]
        );
        // Active stage names are unique without regard to case (the database says so too).
        let cased = vec!["QA".to_owned(), "qa".to_owned()];
        assert_eq!(
            pointers(&stage_names(Some(&cased)).unwrap_err()),
            ["/stages"]
        );
        let bad = vec!["ok".to_owned(), " bad".to_owned()];
        assert_eq!(
            pointers(&stage_names(Some(&bad)).unwrap_err()),
            ["/stages/1"]
        );
    }

    #[test]
    fn descriptions_are_at_most_2000_characters() {
        assert_eq!(check_description("/description", &"x".repeat(2000)), None);
        assert!(check_description("/description", &"x".repeat(2001)).is_some());
    }
}
