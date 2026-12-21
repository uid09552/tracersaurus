//! The real binary with a mock identity provider and a real database (task
//! T1.5, T1.12): tokens in, statuses out. Needs `TRACERSAURUS_TEST_DATABASE_URL`.

mod common;

use std::{
    error::Error,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{Router, routing::get};
use common::{TestDb, TestResult};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};

const KEY_A: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgbX3Wvp3g1MztLMIW5ulWot2tq1wS+NyzRH+vJhjEhkihRANCAARC1PYL+u89IzHtGlz9vpV8Z6WTP2tGyE0PcHOrl5g7tQHE7joyj6FWNWhmTz3NNwDQdfhLRGOLrN1GCVYSTS+E";
const KEY_B: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg7VlluhTAyd2WdIVF1+/YZJ+z3KtI0T9LbdCKWRz94FWhRANCAATohYYCuU7kgpEkAlOkePi6b5uLtAZ66jOvlRIXSj9zSaw5d4v7tLyt2TupcOJL5IcGbeRkPI1q4F4RxFlxWNmq";
const JWKS: &str = r#"{"keys":[{"kty":"EC","crv":"P-256","kid":"a","use":"sig","alg":"ES256",
"x":"QtT2C_rvPSMx7Rpc_b6VfGelkz9rRshND3Bzq5eYO7U","y":"AcTuOjKPoVY1aGZPPc03ANB1-EtEY4us3UYJVhJNL4Q"}]}"#;
const AUD: &str = "tracersaurus";

fn der(base64: &str) -> Vec<u8> {
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in base64.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | table.iter().position(|t| *t == c).unwrap_or(0) as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn token(key: &str, kid: &str, issuer: &str, adjust: impl FnOnce(&mut Value)) -> String {
    let n = now();
    let mut claims = json!({
        "iss": issuer, "aud": AUD, "sub": "alice", "name": "Alice",
        "iat": n, "nbf": n, "exp": n + 600, "tenant": "acme", "roles": ["user"],
    });
    adjust(&mut claims);
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some(kid.to_owned());
    jsonwebtoken::encode(&header, &claims, &EncodingKey::from_ec_der(&der(key))).unwrap_or_default()
}

fn remove(claims: &mut Value, name: &str) {
    if let Some(object) = claims.as_object_mut() {
        object.remove(name);
    }
}

/// The identity provider: discovery document and key set.
async fn idp() -> Result<String, Box<dyn Error>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let discovery = format!(r#"{{"jwks_uri":"http://{address}/realm/certs"}}"#);
    let app = Router::new()
        .route(
            "/realm/.well-known/openid-configuration",
            get(move || async move { discovery }),
        )
        .route("/realm/certs", get(|| async { JWKS }));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(format!("http://{address}/realm"))
}

struct Server {
    child: Child,
    address: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_address() -> Result<String, Box<dyn Error>> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    Ok(format!("127.0.0.1:{port}"))
}

static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn start(args: &[&str], env: &[(&str, &str)]) -> Result<Server, Box<dyn Error>> {
    let _one = STARTING.lock().map_err(|_| "poisoned")?;
    let address = free_address()?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_tracersaurus"));
    command
        .arg("serve")
        .args(["--bind", &address])
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    let child = command.spawn()?;
    let server = Server { child, address };
    let deadline = Instant::now() + Duration::from_secs(10);
    // Ready means a real answer, not an accepted connection.
    while request(&server.address, "GET", "/healthz", &[]).is_err() {
        if Instant::now() >= deadline {
            return Err("the server did not start".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(server)
}

fn request(
    address: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> Result<(u16, String), Box<dyn Error>> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-length: 0\r\n"
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    stream.write_all(format!("{head}\r\n").as_bytes())?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let status = response
        .split_whitespace()
        .nth(1)
        .ok_or("no status line")?
        .parse()?;
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    Ok((status, body))
}

fn me(address: &str, token: Option<&str>) -> Result<(u16, Value), Box<dyn Error>> {
    let header = token.map(|t| format!("Bearer {t}"));
    let headers: Vec<(&str, &str)> = header
        .iter()
        .map(|h| ("authorization", h.as_str()))
        .collect();
    let (status, body) = request(address, "GET", "/api/v1/me", &headers)?;
    Ok((status, serde_json::from_str(&body).unwrap_or(Value::Null)))
}

fn run(args: &[&str], database_url: &str) -> Result<std::process::Output, Box<dyn Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .args(args)
        .env_clear()
        .env("TRACERSAURUS_DATABASE_URL", database_url)
        .output()?)
}

struct Rig {
    db: TestDb,
    server: Server,
    issuer: String,
}

async fn rig() -> Result<Rig, Box<dyn Error>> {
    let db = TestDb::create().await?;
    assert!(run(&["migrate"], &db.url)?.status.success());
    assert!(
        run(&["tenant", "create", "acme"], &db.url)?
            .status
            .success()
    );
    let issuer = idp().await?;
    let server = start(
        &[],
        &[
            ("TRACERSAURUS_DATABASE_URL", &db.url),
            ("TRACERSAURUS_OIDC_ISSUER", &issuer),
            ("TRACERSAURUS_OIDC_AUDIENCE", AUD),
        ],
    )?;
    Ok(Rig { db, server, issuer })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_organization_id_authenticates_only_with_exact_case() -> TestResult {
    let r = rig().await?;
    assert!(
        run(&["tenant", "create", "org_AbC123"], &r.db.url)?
            .status
            .success()
    );
    let good = token(KEY_A, "a", &r.issuer, |c| c["tenant"] = json!("org_AbC123"));
    let (status, body) = me(&r.server.address, Some(&good))?;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["tenant"]["name"], "org_AbC123");
    let wrong = token(KEY_A, "a", &r.issuer, |c| c["tenant"] = json!("org_abc123"));
    assert_eq!(me(&r.server.address, Some(&wrong))?.0, 403);
    drop(r.server);
    r.db.drop().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_valid_token_authenticates_and_every_invalid_one_is_refused() -> TestResult {
    let r = rig().await?;
    let (status, body) = me(
        &r.server.address,
        Some(&token(KEY_A, "a", &r.issuer, |_| {})),
    )?;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["subject"], "alice");
    assert_eq!(body["displayName"], "Alice");
    assert_eq!(body["tenant"]["name"], "acme");
    assert_eq!(body["roles"], json!(["user"]));
    assert_eq!(body["authMethod"], "jwt");
    assert_eq!(body["devMode"], false);

    let n = now();
    let unauthorized: Vec<(&str, String)> = vec![
        (
            "expired",
            token(KEY_A, "a", &r.issuer, |c| c["exp"] = json!(n - 300)),
        ),
        (
            "wrong audience",
            token(KEY_A, "a", &r.issuer, |c| c["aud"] = json!("other")),
        ),
        (
            "wrong issuer",
            token(KEY_A, "a", &r.issuer, |c| {
                c["iss"] = json!("https://evil.example")
            }),
        ),
        ("unknown kid", token(KEY_A, "zzz", &r.issuer, |_| {})),
        ("bad signature", token(KEY_B, "a", &r.issuer, |_| {})),
        (
            "too long lived",
            token(KEY_A, "a", &r.issuer, |c| c["exp"] = json!(n + 7200)),
        ),
        (
            "alg none",
            "eyJhbGciOiJub25lIiwidHlwIjoiSldUIiwia2lkIjoiYSJ9.e30.".to_owned(),
        ),
        ("HS256", {
            let mut h = Header::new(Algorithm::HS256);
            h.kid = Some("a".into());
            EncodingKey::from_secret(b"secret")
                .and_then(|k| {
                    jsonwebtoken::encode(
                        &h,
                        &json!({"iss": r.issuer, "aud": AUD, "exp": n + 60, "iat": n}),
                        &k,
                    )
                })
                .unwrap_or_default()
        }),
    ];
    for (name, token) in &unauthorized {
        assert_eq!(me(&r.server.address, Some(token))?.0, 401, "{name}");
    }
    assert_eq!(me(&r.server.address, None)?.0, 401, "no token");

    let forbidden: Vec<(&str, String)> = vec![
        (
            "missing tenant",
            token(KEY_A, "a", &r.issuer, |c| remove(c, "tenant")),
        ),
        (
            "unknown tenant",
            token(KEY_A, "a", &r.issuer, |c| c["tenant"] = json!("unknown-co")),
        ),
        (
            "demo tenant",
            token(KEY_A, "a", &r.issuer, |c| c["tenant"] = json!("demo")),
        ),
        (
            "missing role",
            token(KEY_A, "a", &r.issuer, |c| remove(c, "roles")),
        ),
        (
            "unknown role",
            token(KEY_A, "a", &r.issuer, |c| c["roles"] = json!(["admin"])),
        ),
    ];
    for (name, token) in &forbidden {
        assert_eq!(me(&r.server.address, Some(token))?.0, 403, "{name}");
    }

    let two = token(KEY_A, "a", &r.issuer, |c| {
        c["roles"] = json!(["viewer", "user"])
    });
    assert_eq!(
        me(&r.server.address, Some(&two))?.1["roles"],
        json!(["user"])
    );
    r.db.drop().await?;
    Ok(())
}

/// `POST /mcp` with a `tools/list` call; the status.
fn mcp_status(address: &str, token: &str) -> Result<u16, Box<dyn Error>> {
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(
        format!(
            "POST /mcp HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\naccept: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response
        .split_whitespace()
        .nth(1)
        .ok_or("no status line")?
        .parse()?)
}

/// With `oidc_mcp_audience` the two audiences are kept apart (task T8b.2): a
/// token for the REST API is refused on `/mcp` and the other way round.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_separate_mcp_audience_keeps_the_two_apart() -> TestResult {
    let db = TestDb::create().await?;
    assert!(run(&["migrate"], &db.url)?.status.success());
    assert!(
        run(&["tenant", "create", "acme"], &db.url)?
            .status
            .success()
    );
    let issuer = idp().await?;
    let server = start(
        &[],
        &[
            ("TRACERSAURUS_DATABASE_URL", &db.url),
            ("TRACERSAURUS_OIDC_ISSUER", &issuer),
            ("TRACERSAURUS_OIDC_AUDIENCE", AUD),
            ("TRACERSAURUS_OIDC_MCP_AUDIENCE", "tracersaurus-mcp"),
        ],
    )?;
    let rest = token(KEY_A, "a", &issuer, |_| {});
    let mcp = token(KEY_A, "a", &issuer, |c| {
        c["aud"] = json!("tracersaurus-mcp")
    });
    assert_eq!(
        me(&server.address, Some(&rest))?.0,
        200,
        "REST token on REST"
    );
    assert_eq!(me(&server.address, Some(&mcp))?.0, 401, "MCP token on REST");
    assert_eq!(mcp_status(&server.address, &mcp)?, 200, "MCP token on MCP");
    assert_eq!(
        mcp_status(&server.address, &rest)?,
        401,
        "REST token on MCP"
    );
    db.drop().await?;
    Ok(())
}

/// Without it `/mcp` takes the tokens of the one audience, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_separate_audience_mcp_takes_the_same_tokens() -> TestResult {
    let r = rig().await?;
    let token = token(KEY_A, "a", &r.issuer, |_| {});
    assert_eq!(mcp_status(&r.server.address, &token)?, 200);
    r.db.drop().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_token_reaches_the_logs() -> TestResult {
    let mut r = rig().await?;
    let good = token(KEY_A, "a", &r.issuer, |_| {});
    let bad = token(KEY_B, "a", &r.issuer, |_| {});
    for t in [&good, &bad] {
        me(&r.server.address, Some(t))?;
    }
    // The key is also fine in a query string or a second header; none is logged.
    request(
        &r.server.address,
        "GET",
        "/api/v1/me",
        &[
            ("authorization", &format!("Bearer {good}")),
            ("x-extra", "1"),
        ],
    )?;
    r.server.child.kill()?;
    let (mut out, mut err) = (String::new(), String::new());
    if let Some(mut s) = r.server.child.stdout.take() {
        s.read_to_string(&mut out)?;
    }
    if let Some(mut s) = r.server.child.stderr.take() {
        s.read_to_string(&mut err)?;
    }
    let logs = out + &err;
    assert!(logs.contains("/api/v1/me"), "requests are logged: {logs}");
    for secret in [
        good.as_str(),
        bad.as_str(),
        good.split('.').nth(1).unwrap_or("x"),
    ] {
        assert!(!logs.contains(secret), "a token leaked into the log");
    }
    assert!(!logs.to_lowercase().contains("bearer "));
    r.db.drop().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_an_identity_provider_every_request_is_unauthorized() -> TestResult {
    let db = TestDb::create().await?;
    assert!(run(&["migrate"], &db.url)?.status.success());
    let server = start(&[], &[("TRACERSAURUS_DATABASE_URL", &db.url)])?;
    assert_eq!(me(&server.address, None)?.0, 401);
    assert_eq!(me(&server.address, Some("anything"))?.0, 401);
    assert_eq!(request(&server.address, "GET", "/healthz", &[])?.0, 200);
    db.drop().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dev_mode_runs_every_request_as_dev_in_demo() -> TestResult {
    let db = TestDb::create().await?;
    assert!(run(&["migrate"], &db.url)?.status.success());
    let server = start(&["--dev-mode"], &[("TRACERSAURUS_DATABASE_URL", &db.url)])?;
    let (status, body) = me(&server.address, None)?;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["subject"], "dev");
    assert_eq!(body["tenant"]["name"], "demo");
    assert_eq!(body["roles"], json!(["user"]));
    assert_eq!(body["authMethod"], "dev");
    assert_eq!(body["devMode"], true);
    // A token is ignored, even a bad one.
    assert_eq!(me(&server.address, Some("garbage"))?.0, 200);
    db.drop().await?;
    Ok(())
}

#[test]
fn an_https_identity_provider_needs_trusted_certificate_authorities_to_start() -> TestResult {
    let address: SocketAddr = free_address()?.parse()?;
    let empty = std::env::temp_dir().join(format!("no-roots-{}.pem", address.port()));
    std::fs::write(&empty, "")?;
    let empty_dir = std::env::temp_dir().join(format!("no-roots-dir-{}", address.port()));
    std::fs::create_dir_all(&empty_dir)?;
    let out = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .args(["serve", "--bind", &address.to_string()])
        .env_clear()
        .env("SSL_CERT_FILE", &empty)
        .env("SSL_CERT_DIR", &empty_dir)
        .env("TRACERSAURUS_DATABASE_URL", "postgres://u:p@127.0.0.1:1/x")
        .env("TRACERSAURUS_OIDC_ISSUER", "https://idp.example.test/realm")
        .env("TRACERSAURUS_OIDC_AUDIENCE", AUD)
        .output()?;
    let _ = std::fs::remove_file(&empty);
    let _ = std::fs::remove_dir(&empty_dir);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("certificate authorities"), "{stderr}");
    Ok(())
}
