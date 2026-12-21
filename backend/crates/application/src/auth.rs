//! Who is calling (design section 4): turns the claims of a verified token
//! into a principal. The token's signature is checked elsewhere
//! (`TokenVerifier`); nothing here trusts a value before that.

use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

use serde_json::Value;
use tracersaurus_domain::{DEV_TENANT_NAME, Role, TenantId, TenantName};

use crate::ports::TokenVerifier;

/// Why a request is not let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// 401: no valid credentials.
    Unauthorized,
    /// 403: valid credentials that do not give access (tenant or role).
    Forbidden,
    /// 503: the check could not be made. Never means access.
    Unavailable,
}

/// How claims are read: names may be dotted paths into nested claims.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimSettings {
    pub tenant_claim: String,
    pub role_claim: String,
    /// Provider role names mapped to ours, before the exact names are tried.
    pub role_mapping: BTreeMap<String, Role>,
}

impl Default for ClaimSettings {
    fn default() -> Self {
        Self {
            tenant_claim: "tenant".to_owned(),
            role_claim: "roles".to_owned(),
            role_mapping: BTreeMap::new(),
        }
    }
}

/// A verified caller, before the tenant is looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub issuer: String,
    pub subject: String,
    pub display_name: String,
    pub tenant: TenantName,
    pub role: Role,
}

/// The value at a dotted path (`realm_access.roles`). A claim whose own name
/// contains dots is found first by its full name.
fn claim<'a>(claims: &'a Value, path: &str) -> Option<&'a Value> {
    if let Some(value) = claims.get(path) {
        return Some(value);
    }
    path.split('.')
        .try_fold(claims, |value, key| value.get(key))
}

fn non_empty_string(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn role_of(name: &str, settings: &ClaimSettings) -> Option<Role> {
    settings
        .role_mapping
        .get(name)
        .copied()
        .or_else(|| Role::parse(name))
}

/// Reads subject, name, tenant and role from the claims of a verified token.
///
/// A missing subject is 401 (no identity). A tenant that is not one valid
/// string, or no known role, is 403. The highest known role wins; names that
/// map to no role are ignored.
pub fn principal_from_claims(
    claims: &Value,
    settings: &ClaimSettings,
) -> Result<Principal, AuthError> {
    let subject = non_empty_string(claims.get("sub")).ok_or(AuthError::Unauthorized)?;
    let issuer = non_empty_string(claims.get("iss")).ok_or(AuthError::Unauthorized)?;
    let display_name = non_empty_string(claims.get("name")).unwrap_or(subject);

    let tenant = non_empty_string(claim(claims, &settings.tenant_claim))
        .and_then(|name| TenantName::from_stored(name).ok())
        .ok_or(AuthError::Forbidden)?;

    let role = match claim(claims, &settings.role_claim) {
        Some(Value::String(name)) => role_of(name, settings),
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|name| role_of(name, settings))
            .max(),
        _ => None,
    }
    .ok_or(AuthError::Forbidden)?;

    Ok(Principal {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        display_name: display_name.to_owned(),
        tenant,
        role,
    })
}

/// How the caller proved who they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    Jwt,
    /// An API key (T4.3): the caller is the key's owner, with at most the key's role.
    ApiKey,
    /// Dev mode: nothing was checked.
    Dev,
}

impl AuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jwt => "jwt",
            Self::ApiKey => "apiKey",
            Self::Dev => "dev",
        }
    }
}

/// The caller of a request: who, in which tenant, with which role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthContext {
    pub method: AuthMethod,
    pub tenant_id: TenantId,
    pub tenant: TenantName,
    /// The user record's id.
    pub user_id: String,
    pub subject: String,
    pub display_name: String,
    pub role: Role,
    /// The public ID of the key, when `method` is `ApiKey`.
    pub api_key_id: Option<String>,
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Tenants and users, as the authentication needs them.
pub trait UserDirectory: Send + Sync {
    /// The id of the tenant with this name, if there is one.
    fn tenant_id<'a>(
        &'a self,
        name: &'a TenantName,
    ) -> Fut<'a, Result<Option<TenantId>, AuthError>>;

    /// Creates or updates the user record of `(tenant, issuer, subject)`: display
    /// name, role and the time the role was seen. Returns the record's id. Two
    /// concurrent first requests create one record.
    fn record_login<'a>(
        &'a self,
        tenant: &'a TenantId,
        principal: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>>;
}

/// The caller of every request in dev mode: the real user record `dev` in the
/// tenant `demo`, created if missing. Nothing about the request is looked at.
pub async fn dev_context(
    directory: &dyn UserDirectory,
    role: Role,
) -> Result<AuthContext, AuthError> {
    let tenant = TenantName::dev();
    let tenant_id = directory
        .tenant_id(&tenant)
        .await?
        .ok_or(AuthError::Unavailable)?;
    let principal = Principal {
        issuer: "dev".to_owned(),
        subject: "dev".to_owned(),
        display_name: "Dev".to_owned(),
        tenant: tenant.clone(),
        role,
    };
    let user_id = directory.record_login(&tenant_id, &principal).await?;
    Ok(AuthContext {
        method: AuthMethod::Dev,
        tenant_id,
        tenant,
        user_id,
        subject: principal.subject,
        display_name: principal.display_name,
        role,
        api_key_id: None,
    })
}

/// Authenticates a bearer token: valid, known tenant, known role, user recorded.
pub struct Authenticator {
    verifier: Arc<dyn TokenVerifier>,
    directory: Arc<dyn UserDirectory>,
    claims: ClaimSettings,
}

impl Authenticator {
    pub fn new(
        verifier: Arc<dyn TokenVerifier>,
        directory: Arc<dyn UserDirectory>,
        claims: ClaimSettings,
    ) -> Self {
        Self {
            verifier,
            directory,
            claims,
        }
    }

    /// `Unauthorized` (401): no valid token. `Forbidden` (403): a valid token
    /// for an unknown tenant, the reserved tenant `demo`, or without a known
    /// role. `Unavailable` (503): the check could not be made.
    pub async fn authenticate(&self, token: &str) -> Result<AuthContext, AuthError> {
        let claims = self.verifier.verify(token).await?;
        let principal = principal_from_claims(&claims, &self.claims)?;
        // `demo` belongs to dev mode: outside it, a token for it is not let in.
        if principal.tenant.as_str() == DEV_TENANT_NAME {
            return Err(AuthError::Forbidden);
        }
        let tenant_id = self
            .directory
            .tenant_id(&principal.tenant)
            .await?
            .ok_or(AuthError::Forbidden)?;
        let user_id = self.directory.record_login(&tenant_id, &principal).await?;
        Ok(AuthContext {
            method: AuthMethod::Jwt,
            tenant_id,
            tenant: principal.tenant,
            user_id,
            subject: principal.subject,
            display_name: principal.display_name,
            role: principal.role,
            api_key_id: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn settings() -> ClaimSettings {
        ClaimSettings::default()
    }

    fn read(claims: Value) -> Result<Principal, AuthError> {
        principal_from_claims(&claims, &settings())
    }

    fn ok() -> Value {
        json!({"iss": "https://idp", "sub": "alice", "name": "Alice", "tenant": "acme", "roles": ["user"]})
    }

    #[test]
    fn a_complete_token_gives_a_principal() {
        let p = read(ok()).unwrap();
        assert_eq!(p.subject, "alice");
        assert_eq!(p.display_name, "Alice");
        assert_eq!(p.issuer, "https://idp");
        assert_eq!(p.tenant.as_str(), "acme");
        assert_eq!(p.role, Role::User);
    }

    #[test]
    fn the_subject_is_required_and_an_empty_one_is_not_one() {
        for claims in [
            json!({"iss": "i", "tenant": "acme", "roles": ["user"]}),
            json!({"iss": "i", "sub": "", "tenant": "acme", "roles": ["user"]}),
            json!({"iss": "i", "sub": 7, "tenant": "acme", "roles": ["user"]}),
        ] {
            assert_eq!(read(claims), Err(AuthError::Unauthorized));
        }
    }

    #[test]
    fn the_display_name_falls_back_to_the_subject() {
        let mut claims = ok();
        claims.as_object_mut().unwrap().remove("name");
        assert_eq!(read(claims).unwrap().display_name, "alice");
        let mut claims = ok();
        claims["name"] = json!("");
        assert_eq!(read(claims).unwrap().display_name, "alice");
    }

    #[test]
    fn the_tenant_must_be_one_valid_string() {
        for bad in [
            json!(["acme"]),
            json!(42),
            json!({"name": "acme"}),
            json!(""),
            json!(null),
            json!("Acme"),
            json!("a"),
            json!("acme corp"),
        ] {
            let mut claims = ok();
            claims["tenant"] = bad.clone();
            assert_eq!(read(claims), Err(AuthError::Forbidden), "{bad}");
        }

        #[test]
        fn tenant_claim_preserves_uppercase_and_underscores() {
            let mut claims = ok();
            claims["tenant"] = json!("org_AbC123");
            assert_eq!(read(claims).unwrap().tenant.as_str(), "org_AbC123");
        }
        let mut claims = ok();
        claims.as_object_mut().unwrap().remove("tenant");
        assert_eq!(read(claims), Err(AuthError::Forbidden));
    }

    #[test]
    fn roles_may_be_a_string_or_an_array_and_the_higher_wins() {
        for (value, expected) in [
            (json!("viewer"), Role::Viewer),
            (json!(["viewer"]), Role::Viewer),
            (json!(["admin", "viewer"]), Role::Viewer),
            (json!(["viewer", "user"]), Role::User),
            (json!(["user", "viewer"]), Role::User),
            (json!("user"), Role::User),
        ] {
            let mut claims = ok();
            claims["roles"] = value.clone();
            assert_eq!(read(claims).unwrap().role, expected, "{value}");
        }
    }

    #[test]
    fn no_known_role_is_forbidden() {
        for value in [
            json!(["admin"]),
            json!([]),
            json!(""),
            json!(null),
            json!(5),
            json!([1, 2]),
            json!({"user": true}),
            json!("User"),
        ] {
            let mut claims = ok();
            claims["roles"] = value.clone();
            assert_eq!(read(claims), Err(AuthError::Forbidden), "{value}");
        }
        let mut claims = ok();
        claims.as_object_mut().unwrap().remove("roles");
        assert_eq!(read(claims), Err(AuthError::Forbidden));
    }

    #[test]
    fn claim_names_can_be_nested_paths() {
        let settings = ClaimSettings {
            tenant_claim: "realm_access.tenant".into(),
            role_claim: "realm_access.roles".into(),
            role_mapping: BTreeMap::new(),
        };
        let claims = json!({"iss": "i", "sub": "a", "realm_access": {"tenant": "acme", "roles": ["viewer"]}});
        let p = principal_from_claims(&claims, &settings).unwrap();
        assert_eq!((p.tenant.as_str(), p.role), ("acme", Role::Viewer));
        // The default names find nothing in this token.
        assert_eq!(read(claims), Err(AuthError::Forbidden));
    }

    #[test]
    fn a_claim_with_dots_in_its_name_is_found_by_its_full_name() {
        let settings = ClaimSettings {
            tenant_claim: "https://acme.example/tenant".into(),
            ..ClaimSettings::default()
        };
        let claims =
            json!({"iss": "i", "sub": "a", "https://acme.example/tenant": "acme", "roles": "user"});
        assert_eq!(
            principal_from_claims(&claims, &settings)
                .unwrap()
                .tenant
                .as_str(),
            "acme"
        );
    }

    #[test]
    fn provider_role_names_can_be_mapped() {
        let mut settings = settings();
        settings
            .role_mapping
            .insert("release-managers".into(), Role::User);
        settings.role_mapping.insert("readers".into(), Role::Viewer);
        let mut claims = ok();
        claims["roles"] = json!(["readers", "release-managers"]);
        assert_eq!(
            principal_from_claims(&claims, &settings).unwrap().role,
            Role::User
        );
        claims["roles"] = json!(["readers"]);
        assert_eq!(
            principal_from_claims(&claims, &settings).unwrap().role,
            Role::Viewer
        );
        // Unmapped names still need to be exact role names.
        claims["roles"] = json!(["admins"]);
        assert_eq!(
            principal_from_claims(&claims, &settings),
            Err(AuthError::Forbidden)
        );
    }

    // --- the use case, with a fake verifier and directory ---

    use std::sync::Mutex;

    struct Verifier(Result<Value, AuthError>);

    impl TokenVerifier for Verifier {
        fn verify<'a>(&'a self, _: &'a str) -> Fut<'a, Result<Value, AuthError>> {
            let result = self.0.clone();
            Box::pin(async move { result })
        }
    }

    #[derive(Default)]
    struct Directory {
        down: bool,
        logins: Mutex<Vec<(String, String, Role)>>,
    }

    const ACME_ID: &str = "11111111-1111-4111-8111-111111111111";

    impl UserDirectory for Directory {
        fn tenant_id<'a>(
            &'a self,
            name: &'a TenantName,
        ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
            Box::pin(async move {
                if self.down {
                    return Err(AuthError::Unavailable);
                }
                Ok(match name.as_str() {
                    "acme" | "demo" => TenantId::new(ACME_ID).ok(),
                    _ => None,
                })
            })
        }

        fn record_login<'a>(
            &'a self,
            _: &'a TenantId,
            principal: &'a Principal,
        ) -> Fut<'a, Result<String, AuthError>> {
            Box::pin(async move {
                if let Ok(mut logins) = self.logins.lock() {
                    logins.push((
                        principal.subject.clone(),
                        principal.display_name.clone(),
                        principal.role,
                    ));
                }
                Ok("user-1".to_owned())
            })
        }
    }

    async fn authenticate(
        verified: Result<Value, AuthError>,
        directory: Arc<Directory>,
    ) -> Result<AuthContext, AuthError> {
        Authenticator::new(Arc::new(Verifier(verified)), directory, settings())
            .authenticate("token")
            .await
    }

    #[tokio::test]
    async fn a_valid_token_for_a_known_tenant_is_let_in_and_recorded() {
        let directory = Arc::new(Directory::default());
        let context = authenticate(Ok(ok()), directory.clone()).await.unwrap();
        assert_eq!(context.method, AuthMethod::Jwt);
        assert_eq!(context.tenant.as_str(), "acme");
        assert_eq!(context.tenant_id.as_str(), ACME_ID);
        assert_eq!(context.user_id, "user-1");
        assert_eq!(context.role, Role::User);
        assert_eq!(
            directory.logins.lock().unwrap().as_slice(),
            [("alice".to_owned(), "Alice".to_owned(), Role::User)]
        );
    }

    #[tokio::test]
    async fn an_unverified_token_is_not_looked_at() {
        let directory = Arc::new(Directory::default());
        for error in [AuthError::Unauthorized, AuthError::Unavailable] {
            assert_eq!(
                authenticate(Err(error), directory.clone()).await,
                Err(error)
            );
        }
        assert!(directory.logins.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_tenant_is_forbidden_and_nothing_is_recorded() {
        let directory = Arc::new(Directory::default());
        let mut claims = ok();
        claims["tenant"] = json!("unknown-co");
        assert_eq!(
            authenticate(Ok(claims), directory.clone()).await,
            Err(AuthError::Forbidden)
        );
        assert!(directory.logins.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_dev_tenant_is_forbidden_outside_dev_mode() {
        let directory = Arc::new(Directory::default());
        let mut claims = ok();
        claims["tenant"] = json!("demo");
        assert_eq!(
            authenticate(Ok(claims), directory.clone()).await,
            Err(AuthError::Forbidden)
        );
        assert!(directory.logins.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failing_directory_never_grants_access() {
        let directory = Arc::new(Directory {
            down: true,
            ..Directory::default()
        });
        assert_eq!(
            authenticate(Ok(ok()), directory).await,
            Err(AuthError::Unavailable)
        );
    }

    #[tokio::test]
    async fn no_known_role_is_forbidden_before_any_lookup() {
        let directory = Arc::new(Directory::default());
        let mut claims = ok();
        claims["roles"] = json!(["admin"]);
        assert_eq!(
            authenticate(Ok(claims), directory.clone()).await,
            Err(AuthError::Forbidden)
        );
        assert!(directory.logins.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_dev_caller_is_user_dev_in_tenant_demo() {
        let directory = Directory::default();
        let context = dev_context(&directory, Role::User).await.unwrap();
        assert_eq!(context.method, AuthMethod::Dev);
        assert_eq!(context.subject, "dev");
        assert_eq!(context.tenant.as_str(), "demo");
        assert_eq!(context.role, Role::User);
        assert_eq!(context.user_id, "user-1");
        assert_eq!(
            directory.logins.lock().unwrap().as_slice(),
            [("dev".to_owned(), "Dev".to_owned(), Role::User)]
        );
    }

    #[tokio::test]
    async fn the_dev_caller_needs_the_demo_tenant() {
        struct NoDemo;
        impl UserDirectory for NoDemo {
            fn tenant_id<'a>(
                &'a self,
                _: &'a TenantName,
            ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
                Box::pin(async { Ok(None) })
            }
            fn record_login<'a>(
                &'a self,
                _: &'a TenantId,
                _: &'a Principal,
            ) -> Fut<'a, Result<String, AuthError>> {
                Box::pin(async { Ok("x".to_owned()) })
            }
        }
        assert_eq!(
            dev_context(&NoDemo, Role::User).await,
            Err(AuthError::Unavailable)
        );
        let down = Directory {
            down: true,
            ..Directory::default()
        };
        assert_eq!(
            dev_context(&down, Role::User).await,
            Err(AuthError::Unavailable)
        );
    }
}
