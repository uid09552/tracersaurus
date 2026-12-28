//! MCP tools against a second tenant, with the real binary, the SBOM worker and
//! a real database (task T8b.8). `cross_tenant.rs` in the api crate covers the
//! tools that run on in-memory stores; this file covers the package, SBOM and
//! dependency tools, which need parsed SBOMs. The caller is tenant `rival` and
//! asks for the ids of tenant `acme`: every tool answers not found or an empty
//! list, and nothing of `acme` shows in any answer. Needs
//! `TRACERSAURUS_TEST_DATABASE_URL`.

mod common;

use std::{
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{Router, routing::get};
use common::{TestDb, TestResult};
use diesel::sql_query;
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};

const KEY_A: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgbX3Wvp3g1MztLMIW5ulWot2tq1wS+NyzRH+vJhjEhkihRANCAARC1PYL+u89IzHtGlz9vpV8Z6WTP2tGyE0PcHOrl5g7tQHE7joyj6FWNWhmTz3NNwDQdfhLRGOLrN1GCVYSTS+E";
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
    while request(
        &server.address,
        "GET",
        "/healthz",
        "",
        "text/plain",
        "",
        &[],
    )
    .is_err()
    {
        if Instant::now() >= deadline {
            return Err("the server did not start".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(server)
}

const BOM: &str = r#"{
  "bomFormat": "CycloneDX", "specVersion": "1.5",
  "metadata": { "component": { "bom-ref": "app", "type": "application", "name": "secret-shop", "version": "1.0.0" } },
  "components": [
    { "bom-ref": "a", "type": "library", "name": "secret-lodash", "version": "4.17.21", "purl": "pkg:npm/secret-lodash@4.17.21" }
  ],
  "dependencies": [ { "ref": "app", "dependsOn": ["a"] } ]
}"#;

fn request(
    address: &str,
    method: &str,
    path: &str,
    token: &str,
    content_type: &str,
    body: &str,
    extra: &[(&str, &str)],
) -> Result<(u16, String), Box<dyn Error>> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\nauthorization: Bearer {token}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n",
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    stream.write_all(format!("{head}\r\n{body}").as_bytes())?;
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
    _worker: Server,
    issuer: String,
}

impl Rig {
    fn token(&self, tenant: &str) -> String {
        token(KEY_A, "a", &self.issuer, |c| c["tenant"] = json!(tenant))
    }

    /// A REST call as `tenant`; JSON in, JSON out.
    fn rest(
        &self,
        tenant: &str,
        method: &str,
        path: &str,
        content_type: &str,
        body: &str,
    ) -> Result<(u16, Value), Box<dyn Error>> {
        let (status, text) = request(
            &self.server.address,
            method,
            &format!("/api/v1{path}"),
            &self.token(tenant),
            content_type,
            body,
            &[],
        )?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// An MCP tool call as `tenant`: the raw JSON-RPC answer.
    fn tool(&self, tenant: &str, name: &str, arguments: Value) -> Result<Value, Box<dyn Error>> {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let (status, text) = request(
            &self.server.address,
            "POST",
            "/mcp",
            &self.token(tenant),
            "application/json",
            &message.to_string(),
            &[("accept", "application/json")],
        )?;
        assert_eq!(status, 200, "{name}: {text}");
        Ok(serde_json::from_str(&text)?)
    }
}

/// A login role in `tracersaurus_app` and `tracersaurus_worker`, as the
/// service and the worker connect: the owner would bypass row-level security.
async fn app_url(db: &TestDb) -> Result<String, Box<dyn Error>> {
    let admin_url = std::env::var("TRACERSAURUS_TEST_DATABASE_URL")?;
    let (_, name) = db.url.rsplit_once('/').ok_or("no database name")?;
    let role = format!("app_{name}");
    let mut admin = AsyncPgConnection::establish(&admin_url).await?;
    sql_query(format!(
        "CREATE ROLE {role} LOGIN PASSWORD 'test' IN ROLE tracersaurus_app, tracersaurus_worker"
    ))
    .execute(&mut admin)
    .await?;
    let (_, rest) = db.url.split_once("://").ok_or("no scheme")?;
    let (_, host_and_db) = rest.rsplit_once('@').unwrap_or(("", rest));
    Ok(format!("postgres://{role}:test@{host_and_db}"))
}

async fn rig() -> Result<Rig, Box<dyn Error>> {
    let db = TestDb::create().await?;
    assert!(run(&["migrate"], &db.url)?.status.success());
    for tenant in ["acme", "rival"] {
        assert!(
            run(&["tenant", "create", tenant], &db.url)?
                .status
                .success()
        );
    }
    let issuer = idp().await?;
    let app_url = app_url(&db).await?;
    let env = [
        ("TRACERSAURUS_DATABASE_URL", app_url.as_str()),
        ("TRACERSAURUS_OIDC_ISSUER", issuer.as_str()),
        ("TRACERSAURUS_OIDC_AUDIENCE", AUD),
    ];
    let server = start(&[], &env)?;
    let worker = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .arg("worker")
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(Rig {
        db,
        server,
        _worker: Server {
            child: worker,
            address: String::new(),
        },
        issuer,
    })
}

fn id(value: &Value) -> Result<String, Box<dyn Error>> {
    Ok(value["id"].as_str().ok_or("no id")?.to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn package_sbom_and_dependency_tools_never_reach_another_tenants_data() -> TestResult {
    let r = rig().await?;
    let json_type = "application/json";
    let (status, project) = r.rest(
        "acme",
        "POST",
        "/projects",
        json_type,
        r#"{"name":"secret-project"}"#,
    )?;
    assert_eq!(status, 201, "{project}");
    let (_, service) = r.rest(
        "acme",
        "POST",
        &format!("/projects/{}/services", id(&project)?),
        json_type,
        r#"{"name":"secret-service"}"#,
    )?;
    let (_, version) = r.rest(
        "acme",
        "PUT",
        &format!("/services/{}/versions/1.0.0", id(&service)?),
        json_type,
        "{}",
    )?;
    let version = id(&version)?;
    let (status, sbom) = r.rest(
        "acme",
        "POST",
        &format!("/service-versions/{version}/sboms"),
        "application/vnd.cyclonedx+json",
        BOM,
    )?;
    assert_eq!(status, 202, "{sbom}");
    let sbom = id(&sbom)?;

    // A stage date, so that the releases overview lists the version.
    let (_, stages) = r.rest(
        "acme",
        "GET",
        &format!("/projects/{}/stages", id(&project)?),
        json_type,
        "",
    )?;
    let stage = id(stages["items"].get(0).ok_or("no stage")?)?;
    let (status, planned) = request(
        &r.server.address,
        "POST",
        &format!("/api/v1/service-versions/{version}/stage-events"),
        &r.token("acme"),
        json_type,
        &json!({"stageId": stage, "kind": "planned", "plannedDate": "2030-01-10"}).to_string(),
        &[("idempotency-key", "releases-probe-1")],
    )?;
    assert_eq!(status, 201, "{planned}");
    let range = json!({"from": "2030-01-01", "to": "2030-01-31"});
    let own = r.tool("acme", "list_releases", range.clone())?;
    assert!(own.to_string().contains("secret-service"), "{own}");
    let own = r.tool("acme", "get_release", json!({"serviceVersionId": version}))?;
    assert!(own.to_string().contains("secret-service"), "{own}");

    // The worker parses the upload; wait until acme sees the package.
    let deadline = Instant::now() + Duration::from_secs(30);
    let package = loop {
        let (_, found) = r.rest("acme", "GET", "/packages?q=secret-lodash", json_type, "")?;
        if let Some(item) = found["items"].as_array().and_then(|items| items.first()) {
            break id(item)?;
        }
        if Instant::now() >= deadline {
            return Err("the worker did not parse the SBOM".into());
        }
        sleep(Duration::from_millis(200));
    };
    let (_, dependencies) = r.rest(
        "acme",
        "GET",
        &format!("/service-versions/{version}/dependencies"),
        json_type,
        "",
    )?;
    let dependency = id(dependencies["items"].get(0).ok_or("no dependency")?)?;

    // Control: the owner reads the data through the same tools.
    let own = r.tool("acme", "search_packages", json!({"q": "secret-lodash"}))?;
    assert!(own.to_string().contains("secret-lodash"), "{own}");

    let probes: Vec<(&str, Value, bool)> = vec![
        ("get_package", json!({"packageId": package}), true),
        ("find_dependents", json!({"packageId": package}), true),
        (
            "update_package_tags",
            json!({"packageId": package, "etag": "\"1\"", "body": {"tags": {"a": "b"}}}),
            true,
        ),
        ("get_sbom", json!({"sbomId": sbom}), true),
        ("list_sboms", json!({"serviceVersionId": version}), true),
        (
            "upload_sbom",
            json!({"serviceVersionId": version, "format": "cyclonedx", "content": BOM}),
            true,
        ),
        (
            "list_dependencies",
            json!({"serviceVersionId": version}),
            true,
        ),
        (
            "add_dependency",
            json!({"serviceVersionId": version, "body": {"target": {"kind": "package", "purl": "pkg:npm/x@1"}}}),
            true,
        ),
        (
            "remove_dependency",
            json!({"serviceVersionId": version, "dependencyId": dependency}),
            true,
        ),
        (
            "get_dependency_graph",
            json!({"serviceVersionId": version}),
            true,
        ),
        (
            "find_service_dependents",
            json!({"serviceVersionId": version}),
            true,
        ),
        // Collections without an id: the rival sees an empty list.
        ("search_packages", json!({"q": "secret"}), false),
        ("list_tag_keys", json!({}), false),
        ("get_release", json!({"serviceVersionId": version}), true),
        ("list_releases", range, false),
    ];
    for (name, arguments, by_id) in probes {
        let answer = r.tool("rival", name, arguments)?;
        let text = answer.to_string();
        for secret in ["secret", &package, &sbom, &dependency, &version] {
            assert!(!text.contains(secret), "{name} leaks {secret}: {text}");
        }
        if by_id {
            assert_eq!(answer["result"]["isError"], true, "{name}: {text}");
            // The status itself: an internal error also mentions "not found".
            let status = answer["result"]["structuredContent"]["status"]
                .as_i64()
                .or_else(|| answer["error"]["data"]["status"].as_i64());
            assert_eq!(status, Some(404), "{name}: {text}");
        }
    }
    let role = format!("app_{}", r.db.url.rsplit('/').next().unwrap_or_default());
    r.db.drop().await?;
    let mut admin =
        AsyncPgConnection::establish(&std::env::var("TRACERSAURUS_TEST_DATABASE_URL")?).await?;
    sql_query(format!("DROP ROLE IF EXISTS {role}"))
        .execute(&mut admin)
        .await?;
    Ok(())
}
