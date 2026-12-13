//! Roles (design section 3): `viewer` reads, `user` reads and writes.

use std::fmt;

/// What a caller may do in their tenant. The order is the rank: `User` is
/// higher than `Viewer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Viewer,
    User,
}

impl Role {
    /// The role named `text` (`viewer` or `user`, exactly), if it is one.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "viewer" => Some(Self::Viewer),
            "user" => Some(Self::User),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::User => "user",
        }
    }

    /// The lower of two roles: what a key may do, given its owner's role.
    pub fn lower(self, other: Self) -> Self {
        self.min(other)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_role_names_parse() {
        assert_eq!(Role::parse("viewer"), Some(Role::Viewer));
        assert_eq!(Role::parse("user"), Some(Role::User));
        for other in ["admin", "User", "VIEWER", "", " user", "user "] {
            assert_eq!(Role::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn user_ranks_above_viewer() {
        assert!(Role::User > Role::Viewer);
        assert_eq!(Role::User.lower(Role::Viewer), Role::Viewer);
        assert_eq!(Role::Viewer.lower(Role::User), Role::Viewer);
        assert_eq!(Role::User.lower(Role::User), Role::User);
    }

    #[test]
    fn roles_display_as_their_names() {
        assert_eq!(Role::Viewer.to_string(), "viewer");
        assert_eq!(Role::User.to_string(), "user");
    }
}
