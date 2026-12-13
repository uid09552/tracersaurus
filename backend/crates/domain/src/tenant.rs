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
}
