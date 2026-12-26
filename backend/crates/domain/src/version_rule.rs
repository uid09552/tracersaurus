//! The optional rule a service sets for its new version strings (REQ-SVC-008,
//! REQ-VER-012). It only narrows [`crate::VersionString`].

use crate::FieldProblem;

/// A pattern is at most this many characters.
const PATTERN_MAX: usize = 200;
const SIZE_LIMIT: usize = 64 * 1024;
const DFA_SIZE_LIMIT: usize = 1024 * 1024;

/// The expression published on semver.org, without its group names.
const SEMVER: &str = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-(?:(?:0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+(?:[0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?";

/// The pattern cannot be used: empty, too long, not a regular expression, or
/// one that compiles to more than the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionRuleError;

impl std::fmt::Display for VersionRuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "must be a regular expression of 1 to 200 characters, without look-around, \
             back-references or (?i), and not too complex",
        )
    }
}

/// What a new version string of a service must look like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionRule {
    SemVer,
    /// A pattern the whole string must match; only [`Self::pattern`] makes one.
    Pattern(String),
}

/// `text` as a pattern, within the limits.
fn compile(text: &str) -> Option<regex::Regex> {
    regex::RegexBuilder::new(text)
        .size_limit(SIZE_LIMIT)
        .dfa_size_limit(DFA_SIZE_LIMIT)
        .build()
        .ok()
}

/// Whether the pattern sets the `i` flag. Refused here, because whether the
/// engine would take it depends on the features other crates switch on.
fn ignores_case(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    let mut class_depth = 0_u32;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => class_depth += 1,
            ']' => class_depth = class_depth.saturating_sub(1),
            '(' if class_depth == 0 => {
                if let Some(rest) = chars.as_str().strip_prefix('?') {
                    let mut flags = rest
                        .chars()
                        .take_while(|f| matches!(f, 'i' | 'm' | 's' | 'u' | 'x' | 'U' | 'R' | '-'));
                    if flags.any(|f| f == 'i') {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// The pattern anchored at both ends. It must compile alone first, so that it
/// cannot close the group around it, and wrapped, so that it cannot comment the
/// end anchor out.
fn whole(pattern: &str) -> Option<regex::Regex> {
    compile(pattern)?;
    compile(&format!(r"\A(?:{pattern})\z"))
}

impl VersionRule {
    pub fn pattern(text: &str) -> Result<Self, VersionRuleError> {
        let length = text.chars().count();
        if !(1..=PATTERN_MAX).contains(&length) || ignores_case(text) || whole(text).is_none() {
            return Err(VersionRuleError);
        }
        Ok(Self::Pattern(text.to_owned()))
    }

    /// The rule of a `format` and `pattern`; `None` for `none`. The problem
    /// points at `/format` or `/pattern`.
    pub fn parse(format: &str, pattern: Option<&str>) -> Result<Option<Self>, FieldProblem> {
        let problem = |field: &str, message: String| FieldProblem {
            pointer: format!("/{field}"),
            message,
        };
        let rule = match (format, pattern) {
            ("regex", Some(text)) => {
                return Self::pattern(text)
                    .map(Some)
                    .map_err(|e| problem("pattern", e.to_string()));
            }
            ("regex", None) => return Err(problem("pattern", "required for regex".to_owned())),
            ("semver", _) => Some(Self::SemVer),
            ("none", _) => None,
            _ => {
                return Err(problem(
                    "format",
                    "must be semver, regex or none".to_owned(),
                ));
            }
        };
        if pattern.is_some() {
            return Err(problem("pattern", "only used with regex".to_owned()));
        }
        Ok(rule)
    }

    pub fn format(&self) -> &'static str {
        match self {
            Self::SemVer => "semver",
            Self::Pattern(_) => "regex",
        }
    }

    /// The pattern of a `regex` rule.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::SemVer => None,
            Self::Pattern(pattern) => Some(pattern),
        }
    }

    pub fn allows(&self, version: &str) -> bool {
        let pattern = match self {
            Self::SemVer => SEMVER,
            Self::Pattern(pattern) => pattern,
        };
        whole(pattern).is_some_and(|r| r.is_match(version))
    }

    /// What a refused version is told.
    pub fn requirement(&self) -> String {
        match self {
            Self::SemVer => "must be a SemVer 2.0.0 version".to_owned(),
            Self::Pattern(pattern) => format!("must match the service's pattern ^{pattern}$"),
        }
    }
}
