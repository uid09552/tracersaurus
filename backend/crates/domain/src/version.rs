//! The version string of a service version (glossary, "Version string";
//! REQ-VER-001 and REQ-VER-005).

use std::fmt;

/// The exact text that names a service version.
///
/// 1 to 128 characters, starting with an ASCII letter or digit and made of
/// ASCII letters, digits and `. _ + ~ -`. Stored exactly as given: never
/// trimmed, lowercased or rewritten, so `1.2` and `1.2.0` are different
/// versions (REQ-VER-001). Ordering lives elsewhere (REQ-VER-002, T4.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionString(String);

/// Why a text is not a valid version string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionStringError {
    Empty,
    TooLong { len: usize },
    BadFirstCharacter,
    BadCharacter { position: usize },
}

impl VersionString {
    pub const MAX_LEN: usize = 128;

    /// Validates `text` and keeps it unchanged. Positions in errors count
    /// characters from 1.
    pub fn new(text: &str) -> Result<Self, VersionStringError> {
        let len = text.chars().count();
        if len == 0 {
            return Err(VersionStringError::Empty);
        }
        if len > Self::MAX_LEN {
            return Err(VersionStringError::TooLong { len });
        }
        for (index, c) in text.chars().enumerate() {
            if index == 0 {
                if !c.is_ascii_alphanumeric() {
                    return Err(VersionStringError::BadFirstCharacter);
                }
            } else if !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '~' | '-')) {
                return Err(VersionStringError::BadCharacter {
                    position: index + 1,
                });
            }
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VersionString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for VersionStringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("version string is empty"),
            Self::TooLong { len } => write!(
                f,
                "version string has {len} characters, at most {} allowed",
                VersionString::MAX_LEN
            ),
            Self::BadFirstCharacter => {
                f.write_str("version string must start with an ASCII letter or digit")
            }
            Self::BadCharacter { position } => write!(
                f,
                "character {position} is not an ASCII letter, digit or one of . _ + ~ -"
            ),
        }
    }
}

impl std::error::Error for VersionStringError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_version_strings() {
        for text in [
            "1",
            "1.2.0",
            "v1.2.0",
            "1.2.0-rc.1+build.7",
            "1.2~rc1",
            "main_abc123",
            "Nightly",
            "2026.12.01",
        ] {
            assert_eq!(
                VersionString::new(text).map(|v| v.as_str().to_owned()),
                Ok(text.to_owned()),
                "{text}"
            );
        }
    }

    #[test]
    fn keeps_the_text_exactly_so_look_alikes_differ() {
        let a = VersionString::new("1.2");
        let b = VersionString::new("1.2.0");
        let c = VersionString::new("v1.2.0");
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_ne!(a, b);
        assert_ne!(b, c);
    }

    #[test]
    fn accepts_exactly_128_characters() {
        let text = "1".repeat(VersionString::MAX_LEN);
        assert!(VersionString::new(&text).is_ok());
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(VersionString::new(""), Err(VersionStringError::Empty));
    }

    #[test]
    fn rejects_more_than_128_characters() {
        let text = "1".repeat(VersionString::MAX_LEN + 1);
        assert_eq!(
            VersionString::new(&text),
            Err(VersionStringError::TooLong { len: 129 })
        );
    }

    #[test]
    fn rejects_a_bad_first_character() {
        for text in ["-1.0", ".1", "_x", "+1", "~1"] {
            assert_eq!(
                VersionString::new(text),
                Err(VersionStringError::BadFirstCharacter),
                "{text}"
            );
        }
    }

    #[test]
    fn rejects_characters_outside_the_set() {
        for (text, position) in [("1.0 beta", 4), ("1.0/2", 4), ("1:0", 2), ("1.0ä", 4)] {
            assert_eq!(
                VersionString::new(text),
                Err(VersionStringError::BadCharacter { position }),
                "{text}"
            );
        }
    }

    #[test]
    fn rejects_whitespace_instead_of_trimming() {
        assert_eq!(
            VersionString::new(" 1.0"),
            Err(VersionStringError::BadFirstCharacter)
        );
        assert_eq!(
            VersionString::new("1.0 "),
            Err(VersionStringError::BadCharacter { position: 4 })
        );
    }
}
