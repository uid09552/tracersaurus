//! Typed configuration (task T1.2).
//!
//! Sources, lowest to highest precedence: built-in defaults, an optional TOML
//! file, environment variables, command-line flags. The result is validated
//! once at startup; an invalid value stops the process with a message naming
//! every problem.
//!
//! Keys are flat. The environment variable for a key is `TRACERSAURUS_` plus
//! the key in upper case (`bind` is `TRACERSAURUS_BIND`). Environment
//! variables that do not name a key are ignored, so `--dev-mode` can never be
//! switched on that way; an unknown key in the file is an error.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    net::SocketAddr,
    path::Path,
};

use garde::Validate;
use serde::{Deserialize, Deserializer};
use tracersaurus_domain::WebhookPolicy;

use crate::webhooks::{KEY_BYTES_MIN, base64_decode};

/// Prefix of every environment variable.
const ENV_PREFIX: &str = "TRACERSAURUS";

/// Every configuration key, in the order the documentation lists them.
pub const KEYS: [&str; 27] = [
    "bind",
    "max_body_bytes",
    "request_timeout_secs",
    "database_url",
    "db_pool_size",
    "db_connect_timeout_secs",
    "oidc_issuer",
    "oidc_audience",
    "oidc_mcp_audience",
    "tenant_claim",
    "role_claim",
    "token_max_lifetime_secs",
    "jwks_url",
    "rate_limit_per_minute",
    "write_rate_per_minute",
    "mcp_rate_per_minute",
    "max_concurrent_requests",
    "shutdown_grace_secs",
    "metrics_bind",
    "quota_projects",
    "quota_services",
    "quota_sboms",
    "quota_sbom_bytes",
    "change_log_retention_days",
    "webhook_allowed_hosts",
    "webhook_private_hosts",
    "webhook_signing_key",
];

/// A value that must never be printed. `Debug` shows a placeholder.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// The service configuration. Validated by [`load`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Address to listen on. Loopback by default.
    #[garde(skip)]
    pub bind: SocketAddr,
    /// Largest accepted request body, in bytes.
    #[garde(range(min = 1, max = 67_108_864))]
    pub max_body_bytes: usize,
    /// Request timeout, in seconds.
    #[garde(range(min = 1, max = 300))]
    pub request_timeout_secs: u64,
    /// PostgreSQL connection URL. A secret: it carries the password.
    #[garde(custom(check_database_url))]
    pub database_url: Option<Secret>,
    /// Largest number of pooled database connections.
    #[garde(range(min = 1, max = 100))]
    pub db_pool_size: u32,
    /// Seconds to wait for a database connection.
    #[garde(range(min = 1, max = 60))]
    pub db_connect_timeout_secs: u64,
    /// OIDC issuer URL. Needs `oidc_audience`.
    #[garde(custom(check_issuer))]
    pub oidc_issuer: Option<String>,
    /// Expected token audience. Needs `oidc_issuer`.
    #[garde(custom(check_audience))]
    pub oidc_audience: Option<String>,
    /// Token audience for `/mcp`, when MCP clients get tokens of their own.
    /// Without it `/mcp` takes the tokens of `oidc_audience`. With it, a token
    /// for one audience is refused on the other's routes. Needs `oidc_issuer`.
    #[garde(custom(check_audience))]
    pub oidc_mcp_audience: Option<String>,
    /// Name of the token claim that holds the tenant.
    #[garde(custom(check_claim_name))]
    pub tenant_claim: String,
    /// Name of the token claim that holds the role.
    #[garde(custom(check_claim_name))]
    pub role_claim: String,
    /// Longest accepted token lifetime (`exp` minus `iat`), in seconds.
    #[garde(range(min = 60, max = 86_400))]
    pub token_max_lifetime_secs: u64,
    /// Address of the issuer's key set. Default: found through the issuer's
    /// OIDC discovery document. Needs `oidc_issuer`.
    #[garde(custom(check_jwks_url))]
    pub jwks_url: Option<String>,
    /// Requests per minute allowed from one client address.
    #[garde(range(min = 1, max = 1_000_000))]
    pub rate_limit_per_minute: u32,
    /// Writes per minute allowed for one tenant, REST and MCP together; more
    /// are answered with 429. 0 switches the limit off.
    #[garde(range(max = 1_000_000))]
    pub write_rate_per_minute: u32,
    /// MCP calls per minute allowed for one caller (an API key, or a user);
    /// more are answered with 429. 0 switches the limit off.
    #[garde(range(max = 1_000_000))]
    pub mcp_rate_per_minute: u32,
    /// Requests handled at once; more are answered with 503.
    #[garde(range(min = 1, max = 100_000))]
    pub max_concurrent_requests: usize,
    /// Seconds in-flight requests get to finish after SIGTERM.
    #[garde(range(min = 1, max = 300))]
    pub shutdown_grace_secs: u64,
    /// Address for the Prometheus `/metrics` listener. Off unless set. Keep it
    /// off the public network: it is not authenticated.
    #[garde(skip)]
    pub metrics_bind: Option<SocketAddr>,
    /// Projects one tenant may have. 0 switches the limit off.
    #[garde(skip)]
    pub quota_projects: u64,
    /// Services one tenant may have. 0 switches the limit off.
    #[garde(skip)]
    pub quota_services: u64,
    /// SBOM revisions one tenant may have. 0 switches the limit off.
    #[garde(skip)]
    pub quota_sboms: u64,
    /// Bytes of SBOM files one tenant may store. 0 switches the limit off.
    #[garde(skip)]
    pub quota_sbom_bytes: u64,
    /// Days the change history is kept; older entries are removed by the
    /// worker. Unset keeps everything. `migrate` stores it in the database.
    #[garde(range(min = 30, max = 36_500))]
    pub change_log_retention_days: Option<u32>,
    /// Hosts webhooks may go to; empty means webhooks are off.
    #[garde(skip)]
    #[serde(deserialize_with = "host_list")]
    pub webhook_allowed_hosts: Vec<String>,
    /// Allowed hosts that may resolve to private addresses.
    #[garde(skip)]
    #[serde(deserialize_with = "host_list")]
    pub webhook_private_hosts: Vec<String>,
    /// At least 32 random bytes in base64; webhook signing secrets are
    /// derived from it. A secret.
    #[garde(custom(check_signing_key))]
    pub webhook_signing_key: Option<Secret>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([127, 0, 0, 1], 8080)),
            max_body_bytes: 1_048_576,
            request_timeout_secs: 30,
            database_url: None,
            db_pool_size: 10,
            db_connect_timeout_secs: 5,
            oidc_issuer: None,
            oidc_audience: None,
            oidc_mcp_audience: None,
            tenant_claim: "tenant".to_owned(),
            role_claim: "roles".to_owned(),
            token_max_lifetime_secs: 3600,
            jwks_url: None,
            rate_limit_per_minute: 600,
            write_rate_per_minute: 300,
            mcp_rate_per_minute: 600,
            max_concurrent_requests: 512,
            shutdown_grace_secs: 25,
            metrics_bind: None,
            quota_projects: 1_000,
            quota_services: 10_000,
            quota_sboms: 100_000,
            quota_sbom_bytes: 10 * 1024 * 1024 * 1024,
            change_log_retention_days: None,
            webhook_allowed_hosts: Vec::new(),
            webhook_private_hosts: Vec::new(),
            webhook_signing_key: None,
        }
    }
}

/// A list in the file; in the environment, entries separated by commas.
fn host_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Hosts {
        Text(String),
        List(Vec<String>),
    }
    Ok(match Hosts::deserialize(deserializer)? {
        Hosts::Text(text) => text
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(str::to_owned)
            .collect(),
        Hosts::List(entries) => entries,
    })
}

/// The value is not repeated in the message.
fn check_signing_key(value: &Option<Secret>, _: &()) -> garde::Result {
    let Some(secret) = value else { return Ok(()) };
    match base64_decode(secret.expose()) {
        Some(key) if key.len() >= KEY_BYTES_MIN => Ok(()),
        _ => Err(garde::Error::new("must be at least 32 bytes in base64")),
    }
}

fn check_jwks_url(value: &Option<String>, _: &()) -> garde::Result {
    match value {
        Some(url)
            if !is_plain(url) || !(url.starts_with("http://") || url.starts_with("https://")) =>
        {
            Err(garde::Error::new("must be an http:// or https:// address"))
        }
        _ => Ok(()),
    }
}

fn is_plain(text: &str) -> bool {
    !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The value is not repeated in the message: it may carry a password.
fn check_database_url(value: &Option<Secret>, _: &()) -> garde::Result {
    let Some(secret) = value else { return Ok(()) };
    let url = secret.expose();
    let rest = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"));
    match rest {
        Some(rest) if !rest.is_empty() && is_plain(url) => Ok(()),
        _ => Err(garde::Error::new(
            "must be a postgres:// or postgresql:// URL without spaces",
        )),
    }
}

fn check_issuer(value: &Option<String>, _: &()) -> garde::Result {
    let Some(issuer) = value else { return Ok(()) };
    let message = "must be an https:// URL (http:// only for localhost)";
    let fail = || Err(garde::Error::new(message));
    if issuer.len() > 2048 || !is_plain(issuer) {
        return fail();
    }
    let (secure, rest) = match (
        issuer.strip_prefix("https://"),
        issuer.strip_prefix("http://"),
    ) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        (None, None) => return fail(),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return fail();
    }
    let host = if authority.starts_with('[') {
        authority.split_inclusive(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    if host.is_empty() || (!secure && !matches!(host, "localhost" | "127.0.0.1" | "[::1]")) {
        return fail();
    }
    Ok(())
}

fn check_audience(value: &Option<String>, _: &()) -> garde::Result {
    let Some(audience) = value else { return Ok(()) };
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-');
    if (1..=200).contains(&audience.len()) && audience.chars().all(allowed) {
        Ok(())
    } else {
        Err(garde::Error::new(
            "must be 1 to 200 characters from A-Z a-z 0-9 . _ : / -",
        ))
    }
}

fn check_claim_name(value: &str, _: &()) -> garde::Result {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '-');
    if (1..=64).contains(&value.len()) && value.chars().all(allowed) {
        Ok(())
    } else {
        Err(garde::Error::new(
            "must be 1 to 64 characters from A-Z a-z 0-9 . _ : / -",
        ))
    }
}

/// Why the configuration could not be loaded: one line per problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(Vec<String>);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid configuration")?;
        for problem in &self.0 {
            write!(f, "\n  - {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

/// Everything [`load`] reads, so tests need no files or process environment.
#[derive(Debug, Default)]
pub struct Sources {
    /// TOML text of the configuration file, if one is used.
    pub file: Option<String>,
    /// Environment variables by full name (`TRACERSAURUS_BIND`).
    pub env: BTreeMap<String, String>,
    /// Values given as command-line flags, by key.
    pub flags: BTreeMap<&'static str, String>,
}

impl Sources {
    /// The process environment. [`load`] uses only the variables that name a key.
    pub fn env_from_process() -> BTreeMap<String, String> {
        std::env::vars().collect()
    }
}

/// Reads the configuration file at `path`.
pub fn read_file(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|error| {
        ConfigError(vec![format!(
            "cannot read the configuration file {}: {error}",
            path.display()
        )])
    })
}

fn error_from(error: &config::ConfigError) -> ConfigError {
    ConfigError(vec![error.to_string()])
}

/// Merges the sources (defaults, file, environment, flags) and validates.
pub fn load(sources: Sources) -> Result<Config, ConfigError> {
    let mut builder = config::Config::builder();
    if let Some(text) = &sources.file {
        builder = builder.add_source(config::File::from_str(text, config::FileFormat::Toml));
    }

    // Only variables that name a key, and not empty ones.
    let env: HashMap<String, String> = KEYS
        .iter()
        .filter_map(|key| {
            let name = format!("{ENV_PREFIX}_{}", key.to_uppercase());
            let value = sources.env.get(&name).filter(|value| !value.is_empty())?;
            Some((name, value.clone()))
        })
        .collect();
    builder = builder.add_source(config::Environment::with_prefix(ENV_PREFIX).source(Some(env)));

    for (key, value) in &sources.flags {
        builder = builder
            .set_override(*key, value.as_str())
            .map_err(|error| error_from(&error))?;
    }

    let config: Config = builder
        .build()
        .and_then(config::Config::try_deserialize)
        .map_err(|error| error_from(&error))?;

    let mut problems: Vec<String> = match config.validate() {
        Ok(()) => Vec::new(),
        Err(report) => report
            .iter()
            .map(|(path, error)| format!("{path}: {error}"))
            .collect(),
    };
    if config.oidc_issuer.is_some() && config.oidc_audience.is_none() {
        problems.push("oidc_audience: required when oidc_issuer is set".to_owned());
    }
    if config.jwks_url.is_some() && config.oidc_issuer.is_none() {
        problems.push("oidc_issuer: required when jwks_url is set".to_owned());
    }
    if config.oidc_mcp_audience.is_some() && config.oidc_audience.is_none() {
        problems.push("oidc_audience: required when oidc_mcp_audience is set".to_owned());
    }
    if config.oidc_audience.is_some() && config.oidc_issuer.is_none() {
        problems.push("oidc_issuer: required when oidc_audience is set".to_owned());
    }

    if let Err(why) =
        WebhookPolicy::new(&config.webhook_allowed_hosts, &config.webhook_private_hosts)
    {
        problems.push(format!("webhook hosts: {why}"));
    }
    if !config.webhook_allowed_hosts.is_empty() && config.webhook_signing_key.is_none() {
        problems.push("webhook_signing_key: required when webhook_allowed_hosts is set".to_owned());
    }

    if problems.is_empty() {
        Ok(config)
    } else {
        Err(ConfigError(problems))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn flags(pairs: &[(&'static str, &str)]) -> BTreeMap<&'static str, String> {
        pairs.iter().map(|(k, v)| (*k, (*v).to_owned())).collect()
    }

    fn load_env(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        load(Sources {
            env: env(pairs),
            ..Sources::default()
        })
    }

    fn problems(result: Result<Config, ConfigError>) -> String {
        assert!(result.is_err(), "expected an error, got {result:?}");
        result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default()
    }

    #[test]
    fn defaults_are_secure_and_valid() {
        let config = load(Sources::default()).unwrap();
        assert_eq!(config, Config::default());
        assert!(config.bind.ip().is_loopback());
        assert_eq!(config.bind.port(), 8080);
        assert_eq!(config.database_url, None);
        assert_eq!(config.oidc_issuer, None);
        assert_eq!(config.tenant_claim, "tenant");
        assert_eq!(config.role_claim, "roles");
    }

    #[test]
    fn metrics_are_off_by_default_and_take_an_address() {
        assert_eq!(load(Sources::default()).unwrap().metrics_bind, None);
        let config = load(Sources {
            env: env(&[("TRACERSAURUS_METRICS_BIND", "127.0.0.1:9090")]),
            ..Sources::default()
        })
        .unwrap();
        assert_eq!(config.metrics_bind.map(|a| a.port()), Some(9090));
    }

    #[test]
    fn the_http_limits_have_defaults_and_ranges() {
        let config = load(Sources::default()).unwrap();
        assert_eq!(config.max_concurrent_requests, 512);
        assert_eq!(config.shutdown_grace_secs, 25);
        for (key, bad) in [
            ("max_concurrent_requests", "0"),
            ("max_concurrent_requests", "100001"),
            ("shutdown_grace_secs", "0"),
            ("shutdown_grace_secs", "301"),
        ] {
            let result = load(Sources {
                file: Some(format!("{key} = {bad}\n")),
                ..Sources::default()
            });
            assert!(
                result.err().is_some_and(|e| e.to_string().contains(key)),
                "{key} = {bad} must be rejected"
            );
        }
    }

    #[test]
    fn file_overrides_defaults() {
        let config = load(Sources {
            file: Some("bind = \"127.0.0.1:9000\"\ndb_pool_size = 20\n".to_owned()),
            ..Sources::default()
        })
        .unwrap();
        assert_eq!(config.bind.port(), 9000);
        assert_eq!(config.db_pool_size, 20);
        assert_eq!(config.request_timeout_secs, 30);
    }

    #[test]
    fn environment_overrides_file() {
        let config = load(Sources {
            file: Some("bind = \"127.0.0.1:9000\"\ndb_pool_size = 20\n".to_owned()),
            env: env(&[("TRACERSAURUS_BIND", "127.0.0.1:9100")]),
            ..Sources::default()
        })
        .unwrap();
        assert_eq!(config.bind.port(), 9100);
        assert_eq!(config.db_pool_size, 20);
    }

    #[test]
    fn flags_override_environment() {
        let config = load(Sources {
            file: Some("bind = \"127.0.0.1:9000\"\n".to_owned()),
            env: env(&[("TRACERSAURUS_BIND", "127.0.0.1:9100")]),
            flags: flags(&[("bind", "127.0.0.1:9200")]),
        })
        .unwrap();
        assert_eq!(config.bind.port(), 9200);
    }

    #[test]
    fn every_source_sets_a_different_key() {
        let config = load(Sources {
            file: Some(
                "db_pool_size = 20\nrequest_timeout_secs = 40\nmax_body_bytes = 2000\n".to_owned(),
            ),
            env: env(&[
                ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "50"),
                ("TRACERSAURUS_MAX_BODY_BYTES", "3000"),
            ]),
            flags: flags(&[("max_body_bytes", "4000")]),
        })
        .unwrap();
        assert_eq!(config.db_pool_size, 20);
        assert_eq!(config.request_timeout_secs, 50);
        assert_eq!(config.max_body_bytes, 4000);
    }

    #[test]
    fn an_empty_environment_variable_counts_as_unset() {
        let config = load_env(&[("TRACERSAURUS_BIND", "")]).unwrap();
        assert_eq!(config.bind, Config::default().bind);
    }

    #[test]
    fn dev_mode_is_not_a_configuration_key() {
        // In the environment it is ignored, like any variable that names no key.
        let config = load_env(&[("TRACERSAURUS_DEV_MODE", "true")]).unwrap();
        assert_eq!(config, Config::default());
        // In the file it is an error, so a copied file cannot carry it.
        let message = problems(load(Sources {
            file: Some("dev_mode = true\n".to_owned()),
            ..Sources::default()
        }));
        assert!(message.contains("dev_mode"), "{message}");
    }

    #[test]
    fn unrelated_environment_variables_are_ignored() {
        let config = load_env(&[
            ("PATH", "/usr/bin"),
            ("TRACERSAURUS_CONFIG", "/etc/tracersaurus.toml"),
            ("TRACERSAURUS_OIDC_CLIENT_ID", "ui"),
        ])
        .unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn a_typo_in_the_file_is_an_error() {
        let message = problems(load(Sources {
            file: Some("max_body_byte = 10\n".to_owned()),
            ..Sources::default()
        }));
        assert!(message.contains("max_body_byte"), "{message}");
    }

    #[test]
    fn a_file_that_is_not_toml_is_an_error() {
        let message = problems(load(Sources {
            file: Some("bind = = =".to_owned()),
            ..Sources::default()
        }));
        assert!(message.starts_with("invalid configuration"), "{message}");
    }

    #[test]
    fn a_value_of_the_wrong_type_names_the_key() {
        for (key, value) in [
            ("TRACERSAURUS_BIND", "nope"),
            ("TRACERSAURUS_DB_POOL_SIZE", "many"),
            ("TRACERSAURUS_MAX_BODY_BYTES", "-1"),
        ] {
            let message = problems(load_env(&[(key, value)]));
            let name = key.trim_start_matches("TRACERSAURUS_").to_lowercase();
            assert!(message.contains(&name), "{key}: {message}");
        }
    }

    #[test]
    fn out_of_range_values_are_rejected_with_the_key_name() {
        for (key, value) in [
            ("TRACERSAURUS_MAX_BODY_BYTES", "0"),
            ("TRACERSAURUS_MAX_BODY_BYTES", "67108865"),
            ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "0"),
            ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "301"),
            ("TRACERSAURUS_DB_POOL_SIZE", "0"),
            ("TRACERSAURUS_DB_POOL_SIZE", "101"),
            ("TRACERSAURUS_DB_CONNECT_TIMEOUT_SECS", "0"),
            ("TRACERSAURUS_RATE_LIMIT_PER_MINUTE", "0"),
        ] {
            let message = problems(load_env(&[(key, value)]));
            let name = key.trim_start_matches("TRACERSAURUS_").to_lowercase();
            assert!(message.contains(&name), "{key}={value}: {message}");
        }
    }

    #[test]
    fn range_edges_are_accepted() {
        let config = load_env(&[
            ("TRACERSAURUS_MAX_BODY_BYTES", "67108864"),
            ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "1"),
            ("TRACERSAURUS_DB_POOL_SIZE", "100"),
        ])
        .unwrap();
        assert_eq!(config.max_body_bytes, 67_108_864);
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let error = load_env(&[
            ("TRACERSAURUS_DB_POOL_SIZE", "0"),
            ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "0"),
        ])
        .unwrap_err();
        assert_eq!(error.to_string().matches("\n  - ").count(), 2, "{error}");
    }

    #[test]
    fn database_url_must_be_a_postgres_url() {
        assert!(load_env(&[("TRACERSAURUS_DATABASE_URL", "postgres://u:p@db/app")]).is_ok());
        assert!(load_env(&[("TRACERSAURUS_DATABASE_URL", "postgresql://u:p@db:5432/app")]).is_ok());
        for bad in ["mysql://u:p@db/app", "db", "postgres://", "postgres:// u"] {
            let message = problems(load_env(&[("TRACERSAURUS_DATABASE_URL", bad)]));
            assert!(message.contains("database_url"), "{bad}: {message}");
        }
    }

    #[test]
    fn a_rejected_database_url_never_shows_its_password() {
        let message = problems(load_env(&[(
            "TRACERSAURUS_DATABASE_URL",
            "mysql://admin:hunter2@db/app",
        )]));
        assert!(!message.contains("hunter2"), "{message}");
    }

    #[test]
    fn secrets_are_redacted_in_debug_output() {
        let config = load_env(&[(
            "TRACERSAURUS_DATABASE_URL",
            "postgres://admin:hunter2@db/app",
        )])
        .unwrap();
        let shown = format!("{config:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(!shown.contains("admin"), "{shown}");
        assert!(shown.contains("[redacted]"), "{shown}");
        assert_eq!(
            config.database_url.as_ref().map(Secret::expose),
            Some("postgres://admin:hunter2@db/app")
        );
    }

    #[test]
    fn issuer_needs_https_except_for_localhost() {
        let ok = |issuer: &str| {
            load_env(&[
                ("TRACERSAURUS_OIDC_ISSUER", issuer),
                ("TRACERSAURUS_OIDC_AUDIENCE", "tracersaurus"),
            ])
        };
        assert!(ok("https://id.example.org/realms/acme").is_ok());
        assert!(ok("http://localhost:8081/realms/dev").is_ok());
        assert!(ok("http://127.0.0.1:8081/realms/dev").is_ok());
        assert!(ok("http://[::1]:8081/realms/dev").is_ok());
        for bad in [
            "http://id.example.org/realms/acme",
            "ftp://id.example.org",
            "id.example.org",
            "https://",
            "https://id.example.org/ x",
            "http://localhost.evil.example/",
        ] {
            let message = problems(ok(bad));
            assert!(message.contains("oidc_issuer"), "{bad}: {message}");
        }
    }

    #[test]
    fn the_mcp_audience_needs_the_audience_and_the_mcp_rate_defaults_on() {
        let alone = problems(load_env(&[(
            "TRACERSAURUS_OIDC_MCP_AUDIENCE",
            "tracersaurus-mcp",
        )]));
        assert!(alone.contains("oidc_audience"), "{alone}");
        let config = load_env(&[]).unwrap();
        assert_eq!(config.mcp_rate_per_minute, 600);
        assert!(config.oidc_mcp_audience.is_none());
        assert!(load_env(&[("TRACERSAURUS_MCP_RATE_PER_MINUTE", "1000001")]).is_err());
    }

    #[test]
    fn issuer_and_audience_go_together() {
        let only_issuer = problems(load_env(&[(
            "TRACERSAURUS_OIDC_ISSUER",
            "https://id.example.org",
        )]));
        assert!(only_issuer.contains("oidc_audience"), "{only_issuer}");
        let only_audience = problems(load_env(&[("TRACERSAURUS_OIDC_AUDIENCE", "tracersaurus")]));
        assert!(only_audience.contains("oidc_issuer"), "{only_audience}");
    }

    #[test]
    fn claim_names_are_checked() {
        let ok = load_env(&[
            ("TRACERSAURUS_TENANT_CLAIM", "https://acme.example/tenant"),
            ("TRACERSAURUS_ROLE_CLAIM", "realm_access.roles"),
        ])
        .unwrap();
        assert_eq!(ok.tenant_claim, "https://acme.example/tenant");
        for (key, bad) in [
            ("TRACERSAURUS_TENANT_CLAIM", " "),
            ("TRACERSAURUS_ROLE_CLAIM", "ro les"),
            ("TRACERSAURUS_ROLE_CLAIM", "rôles"),
            ("TRACERSAURUS_TENANT_CLAIM", &"t".repeat(65)),
        ] {
            let message = problems(load_env(&[(key, bad)]));
            let name = key.trim_start_matches("TRACERSAURUS_").to_lowercase();
            assert!(message.contains(&name), "{key}={bad}: {message}");
        }
    }

    #[test]
    fn reading_a_missing_file_names_the_path() {
        let error = read_file(Path::new("/nonexistent/tracersaurus.toml")).unwrap_err();
        assert!(error.to_string().contains("/nonexistent/tracersaurus.toml"));
    }

    /// REQ-AUD-008: a period under 30 days is refused.
    #[test]
    fn the_change_history_is_kept_for_30_to_36500_days_or_for_ever() {
        assert_eq!(
            load(Sources::default()).unwrap().change_log_retention_days,
            None
        );
        let name = "TRACERSAURUS_CHANGE_LOG_RETENTION_DAYS";
        for good in [30, 36_500] {
            let config = load_env(&[(name, &good.to_string())]).unwrap();
            assert_eq!(config.change_log_retention_days, Some(good));
        }
        for bad in ["29", "36501", "0"] {
            let message = problems(load_env(&[(name, bad)]));
            assert!(
                message.contains("change_log_retention_days"),
                "{bad}: {message}"
            );
        }
    }

    const SIGNING_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const HOSTS: &str = "TRACERSAURUS_WEBHOOK_ALLOWED_HOSTS";
    const PRIVATE: &str = "TRACERSAURUS_WEBHOOK_PRIVATE_HOSTS";
    const KEY: &str = "TRACERSAURUS_WEBHOOK_SIGNING_KEY";

    /// REQ-WHK-003: webhooks are off until the operator allows hosts.
    #[test]
    fn webhooks_are_off_by_default_and_take_lists_of_hosts() {
        let config = load(Sources::default()).unwrap();
        assert!(config.webhook_allowed_hosts.is_empty());
        assert!(config.webhook_private_hosts.is_empty());
        assert_eq!(config.webhook_signing_key, None);
        let config = load_env(&[
            (
                HOSTS,
                "hooks.example.com, *.example.org,relay.internal:8443",
            ),
            (PRIVATE, "relay.internal"),
            (KEY, SIGNING_KEY),
        ])
        .unwrap();
        assert_eq!(
            config.webhook_allowed_hosts,
            ["hooks.example.com", "*.example.org", "relay.internal:8443"]
        );
        assert_eq!(config.webhook_private_hosts, ["relay.internal"]);
        let file = load(Sources {
            file: Some(format!(
                "webhook_allowed_hosts = [\"hooks.example.com\"]\n\
                 webhook_signing_key = \"{SIGNING_KEY}\"\n"
            )),
            ..Sources::default()
        })
        .unwrap();
        assert_eq!(file.webhook_allowed_hosts, ["hooks.example.com"]);
    }

    #[test]
    fn allowed_hosts_need_a_signing_key_of_32_bytes() {
        let message = problems(load_env(&[(HOSTS, "hooks.example.com")]));
        assert!(message.contains("webhook_signing_key"), "{message}");
        // 31 bytes, and text that is no base64.
        for bad in [
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHg==",
            "not-base64-but-long-enough-to-be-32-bytes-or-more!",
        ] {
            let message = problems(load_env(&[(HOSTS, "hooks.example.com"), (KEY, bad)]));
            assert!(message.contains("webhook_signing_key"), "{message}");
            assert!(!message.contains(bad), "{message}");
            assert!(load_env(&[(KEY, bad)]).is_err(), "a bad key is never taken");
        }
    }

    #[test]
    fn a_bad_host_entry_stops_the_start() {
        for (name, bad) in [
            (HOSTS, "https://hooks.example.com"),
            (PRIVATE, "*.internal"),
        ] {
            let message = problems(load_env(&[(name, bad), (KEY, SIGNING_KEY)]));
            assert!(message.contains(bad), "{message}");
        }
    }

    #[test]
    fn the_signing_key_is_never_shown() {
        let config = load_env(&[(KEY, SIGNING_KEY)]).unwrap();
        let shown = format!("{config:?}");
        assert!(!shown.contains("AAECAw"), "{shown}");
        assert_eq!(
            config.webhook_signing_key.as_ref().map(Secret::expose),
            Some(SIGNING_KEY)
        );
    }

    #[test]
    fn every_listed_key_is_a_real_key() {
        // The file accepts exactly the keys in `KEYS` (unknown keys are rejected above).
        for key in KEYS {
            let value = match key {
                "bind" | "metrics_bind" => "\"127.0.0.1:8080\"",
                "database_url" | "oidc_issuer" | "oidc_audience" | "oidc_mcp_audience"
                | "jwks_url" => {
                    continue;
                }
                "token_max_lifetime_secs" => "600",
                "change_log_retention_days" => "90",
                "webhook_allowed_hosts" | "webhook_private_hosts" => "[]",
                "webhook_signing_key" => {
                    continue;
                }
                "tenant_claim" | "role_claim" => "\"x\"",
                _ => "5",
            };
            let result = load(Sources {
                file: Some(format!("{key} = {value}\n")),
                ..Sources::default()
            });
            assert!(result.is_ok(), "{key}: {result:?}");
        }
    }

    #[test]
    fn token_lifetime_and_key_set_address_are_checked() {
        let load_file = |text: &str| {
            load(Sources {
                file: Some(text.to_owned()),
                ..Sources::default()
            })
        };
        assert_eq!(load_file("").unwrap().token_max_lifetime_secs, 3600);
        for bad in ["59", "86401", "0"] {
            let message = load_file(&format!("token_max_lifetime_secs = {bad}\n"))
                .unwrap_err()
                .to_string();
            assert!(
                message.contains("token_max_lifetime_secs"),
                "{bad}: {message}"
            );
        }
        for ok in ["60", "86400"] {
            assert!(load_file(&format!("token_max_lifetime_secs = {ok}\n")).is_ok());
        }
        let with_issuer = |url: &str| {
            load_file(&format!(
                "oidc_issuer = \"https://idp.example.test\"\noidc_audience = \"a\"\njwks_url = \"{url}\"\n"
            ))
        };
        assert!(with_issuer("https://idp.example.test/certs").is_ok());
        assert!(with_issuer("ftp://idp/certs").is_err());
        assert!(with_issuer("idp/certs").is_err());
        let alone = load_file("jwks_url = \"https://idp.example.test/certs\"\n")
            .unwrap_err()
            .to_string();
        assert!(alone.contains("oidc_issuer"), "{alone}");
    }
}
