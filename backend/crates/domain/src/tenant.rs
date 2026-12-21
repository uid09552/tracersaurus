//! Tenant identity (ADR 0002). Every row belongs to one tenant.

use std::fmt;

/// The identifier of a tenant: a UUID in its canonical lowercase text form
/// (`8-4-4-4-12` hexadecimal digits). Validated once here, so the database
/// layer never passes an arbitrary string into the tenant setting.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TenantId(String);

/// Why a text is not a tenant id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenantIdError;

impl fmt::Display for TenantIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a tenant id: expected a lowercase UUID")
    }
}

impl std::error::Error for TenantIdError {}

impl TenantId {
    pub fn new(text: &str) -> Result<Self, TenantIdError> {
        let groups: Vec<&str> = text.split('-').collect();
        let shape_ok = groups.len() == 5
            && groups
                .iter()
                .zip([8, 4, 4, 4, 12])
                .all(|(group, len)| group.len() == len);
        let digits_ok = text
            .bytes()
            .all(|b| b == b'-' || b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if shape_ok && digits_ok {
            Ok(Self(text.to_owned()))
        } else {
            Err(TenantIdError)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The name of a tenant: what the token's tenant claim carries, compared exactly
/// ([ADR 0015](../../../docs/decisions/0015-tenant-provisioning.md)).
///
/// 3 to 63 characters: lowercase ASCII letters, digits and `-`, starting with a
/// letter and not ending with `-`. The same shape as a DNS label, so it is safe
/// in logs, URLs and metric labels. Some names are reserved.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TenantName(String);

/// Why a text cannot be the name of a new tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantNameError {
    /// Not 3 to 63 lowercase letters, digits or `-`, starting with a letter and
    /// not ending with `-`.
    Shape,
    /// `demo` belongs to dev mode.
    DevModeOnly,
    /// Kept for future use.
    Reserved,
}

impl fmt::Display for TenantNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shape => {
                "a tenant name has 3 to 63 characters: lowercase letters, digits and '-', \
                 starting with a letter and not ending with '-'"
            }
            Self::DevModeOnly => "the tenant name 'demo' is reserved for dev mode",
            Self::Reserved => "this tenant name is reserved (admin, system, default, public)",
        })
    }
}

impl std::error::Error for TenantNameError {}

/// The tenant that dev mode runs in.
pub const DEV_TENANT_NAME: &str = "demo";

const RESERVED: [&str; 4] = ["admin", "system", "default", "public"];

fn has_tenant_name_shape(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    (3..=63).contains(&bytes.len())
        && first.is_ascii_lowercase()
        && (last.is_ascii_lowercase() || last.is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

impl TenantName {
    /// The name of a tenant created outside dev mode: valid shape, not reserved.
    pub fn new(text: &str) -> Result<Self, TenantNameError> {
        if !has_tenant_name_shape(text) {
            return Err(TenantNameError::Shape);
        }
        if text == DEV_TENANT_NAME {
            return Err(TenantNameError::DevModeOnly);
        }
        if RESERVED.contains(&text) {
            return Err(TenantNameError::Reserved);
        }
        Ok(Self(text.to_owned()))
    }

    /// The tenant of dev mode.
    pub fn dev() -> Self {
        Self(DEV_TENANT_NAME.to_owned())
    }

    /// A name read back from the database, which already passed `new`.
    pub fn from_stored(text: &str) -> Result<Self, TenantNameError> {
        if has_tenant_name_shape(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(TenantNameError::Shape)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TenantName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The optional display name of a tenant, shown in the UI: 1 to 200
/// characters without control characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantDisplayName(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TenantDisplayNameError;

impl fmt::Display for TenantDisplayNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a display name has 1 to 200 characters and no control characters")
    }
}

impl std::error::Error for TenantDisplayNameError {}

impl TenantDisplayName {
    pub fn new(text: &str) -> Result<Self, TenantDisplayNameError> {
        let len = text.chars().count();
        if (1..=200).contains(&len) && !text.chars().any(char::is_control) {
            Ok(Self(text.to_owned()))
        } else {
            Err(TenantDisplayNameError)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_canonical_lowercase_uuid() {
        let id = TenantId::new("0b8c2c1e-5a4f-4d36-9f0a-1e2d3c4b5a69").unwrap();
        assert_eq!(id.as_str(), "0b8c2c1e-5a4f-4d36-9f0a-1e2d3c4b5a69");
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "",
            "demo",
            "0B8C2C1E-5A4F-4D36-9F0A-1E2D3C4B5A69",
            "0b8c2c1e5a4f4d369f0a1e2d3c4b5a69",
            "0b8c2c1e-5a4f-4d36-9f0a-1e2d3c4b5a6",
            "0b8c2c1e-5a4f-4d36-9f0a-1e2d3c4b5a69 ",
            "0b8c2c1e-5a4f-4d36-9f0a-1e2d3c4b5a6g",
            "'; drop table tenants; --",
        ] {
            assert!(TenantId::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tenant_names_follow_the_dns_label_shape() {
        for good in [
            "acme",
            "acme-corp",
            "a1b",
            "abc",
            &format!("a{}b", "x".repeat(61)),
        ] {
            assert_eq!(
                TenantName::new(good).map(|n| n.to_string()),
                Ok(good.to_owned()),
                "{good}"
            );
        }
        for bad in [
            "",
            "ab",
            "Acme",
            "1acme",
            "-acme",
            "acme-",
            "ac_me",
            "ac me",
            "acmé",
            "acme.corp",
            &"x".repeat(64),
        ] {
            assert_eq!(TenantName::new(bad), Err(TenantNameError::Shape), "{bad:?}");
        }
    }

    #[test]
    fn demo_is_for_dev_mode_and_some_names_are_kept_back() {
        assert_eq!(TenantName::new("demo"), Err(TenantNameError::DevModeOnly));
        for reserved in ["admin", "system", "default", "public"] {
            assert_eq!(TenantName::new(reserved), Err(TenantNameError::Reserved));
        }
        assert_eq!(TenantName::dev().as_str(), "demo");
    }

    #[test]
    fn tenant_names_allow_uppercase_and_underscores_without_normalization() {
        for name in ["org_AbC123", "Acme", "ac_me", "ORG_123"] {
            assert_eq!(
                TenantName::new(name).map(|name| name.to_string()),
                Ok(name.to_owned())
            );
            assert_eq!(
                TenantName::from_stored(name).map(|name| name.to_string()),
                Ok(name.to_owned())
            );
        }
        for name in ["_acme", "acme_", "Acme!", "Äcme"] {
            assert_eq!(TenantName::new(name), Err(TenantNameError::Shape));
        }
    }

    #[test]
    fn reserved_tenant_names_are_case_insensitive() {
        for name in ["Demo", "dEmO"] {
            assert_eq!(TenantName::new(name), Err(TenantNameError::DevModeOnly));
        }
        for name in ["ADMIN", "System", "DEFAULT", "Public"] {
            assert_eq!(TenantName::new(name), Err(TenantNameError::Reserved));
        }
    }

    #[test]
    fn the_error_messages_name_the_rule() {
        assert!(TenantNameError::Shape.to_string().contains("3 to 63"));
        assert!(
            TenantNameError::DevModeOnly
                .to_string()
                .contains("dev mode")
        );
    }

    #[test]
    fn display_names_have_a_length_and_no_control_characters() {
        assert!(TenantDisplayName::new("Acme Inc").is_ok());
        assert!(TenantDisplayName::new(&"é".repeat(200)).is_ok());
        for bad in ["", &"x".repeat(201), "a\nb", "tab\there"] {
            assert!(TenantDisplayName::new(bad).is_err(), "{bad:?}");
        }
    }
}
