//! `serve --dev-mode` as the real binary (task T1.12, design section 6): the
//! safeguards that keep it from running anywhere but a developer's machine.
//! Database tests need `TRACERSAURUS_TEST_DATABASE_URL`.

mod common;

use std::{
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use common::{TestDb, TestResult};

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

fn free_port() -> Result<u16, Box<dyn Error>> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn command(args: &[&str], env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tracersaurus"));
    command
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    command
}

/// Runs a command that must stop by itself.
fn run_to_exit(args: &[&str], env: &[(&str, &str)]) -> Result<Output, Box<dyn Error>> {
    let child = command(args, env).spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut child = child;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err("the process did not stop".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(child.wait_with_output()?)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Tests run in parallel threads: one at a time picks a port and waits for the
/// server on it, so two never get the same free port.
static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn start(args: &[&str], env: &[(&str, &str)]) -> Result<Server, Box<dyn Error>> {
    let _one_at_a_time = STARTING.lock().map_err(|_| "poisoned")?;
    let address = format!("127.0.0.1:{}", free_port()?);
    let mut all = vec!["serve", "--bind", address.as_str()];
    all.extend_from_slice(args);
    let child = command(&all, env).spawn()?;
    let server = Server { child, address };
    let deadline = Instant::now() + Duration::from_secs(10);
    // Ready means a real answer, not an accepted connection: the probe asks for /healthz.
    while get(&server.address, "localhost", "/healthz").is_err() {
        if Instant::now() >= deadline {
            return Err("the server did not start".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(server)
}

fn get(address: &str, host: &str, path: &str) -> Result<(u16, String), Box<dyn Error>> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let code = response
        .split_whitespace()
        .nth(1)
        .ok_or("no status line")?
        .parse()?;
    Ok((code, response.to_lowercase()))
}

fn post(address: &str, path: &str, body: &str) -> Result<(u16, String), Box<dyn Error>> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let code = response
        .split_whitespace()
        .nth(1)
        .ok_or("no status line")?
        .parse()?;
    Ok((code, response))
}

const DB: &str = "TRACERSAURUS_DATABASE_URL";

#[test]
fn a_bind_address_that_is_not_loopback_is_refused() -> TestResult {
    for bind in ["0.0.0.0:18080", "[::]:18080", "192.0.2.1:18080"] {
        let out = run_to_exit(&["serve", "--dev-mode", "--bind", bind], &[])?;
        assert_eq!(out.status.code(), Some(1), "{bind}");
        let stderr = text(&out.stderr);
        assert!(stderr.contains("loopback"), "{bind}: {stderr}");
    }
    Ok(())
}

#[test]
fn a_metrics_address_that_is_not_loopback_is_refused() -> TestResult {
    let out = run_to_exit(
        &["serve", "--dev-mode", "--bind", "127.0.0.1:18081"],
        &[("TRACERSAURUS_METRICS_BIND", "0.0.0.0:19090")],
    )?;
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("loopback"));
    Ok(())
}

#[test]
fn a_configured_identity_provider_is_refused() -> TestResult {
    let out = run_to_exit(
        &["serve", "--dev-mode", "--bind", "127.0.0.1:18082"],
        &[
            ("TRACERSAURUS_OIDC_ISSUER", "https://idp.example.test"),
            ("TRACERSAURUS_OIDC_AUDIENCE", "tracersaurus"),
        ],
    )?;
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("oidc_issuer"),
        "{}",
        text(&out.stderr)
    );
    Ok(())
}

#[test]
fn the_dev_role_needs_dev_mode_and_a_known_role() -> TestResult {
    for args in [
        &["serve", "--dev-role", "viewer"][..],
        &["serve", "--dev-mode", "--dev-role", "admin"],
        &["serve", "--dev-mode", "--dev-role"],
    ] {
        let out = run_to_exit(args, &[])?;
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    Ok(())
}

#[tokio::test]
async fn dev_mode_can_run_as_a_viewer() -> TestResult {
    let db = TestDb::create().await?;
    let migrate = run_to_exit(&["migrate"], &[(DB, &db.url)])?;
    assert!(migrate.status.success());
    for (args, role) in [
        (&["--dev-mode", "--dev-role", "viewer"][..], "viewer"),
        (&["--dev-mode"][..], "user"),
    ] {
        let server = start(args, &[(DB, &db.url)])?;
        let (status, response) = get(&server.address, "localhost", "/api/v1/me")?;
        assert_eq!(status, 200, "{response}");
        assert!(
            response.contains(&format!("\"roles\":[\"{role}\"]")),
            "{response}"
        );
        assert!(response.contains("\"devmode\":true"), "{response}");
    }
    db.drop().await?;
    Ok(())
}

#[test]
fn dev_mode_needs_a_database_and_says_so() -> TestResult {
    let out = run_to_exit(&["serve", "--dev-mode", "--bind", "127.0.0.1:18083"], &[])?;
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("database_url"));
    Ok(())
}

#[test]
fn an_environment_variable_cannot_turn_dev_mode_on() -> TestResult {
    let server = start(
        &[],
        &[("TRACERSAURUS_DEV_MODE", "true"), ("DEV_MODE", "true")],
    )?;
    let (status, response) = get(&server.address, "localhost", "/healthz")?;
    assert_eq!(status, 200);
    assert!(!response.contains("x-tracersaurus-dev-mode"), "{response}");
    // Normal mode does not check the Host header.
    assert_eq!(get(&server.address, "api.example.com", "/healthz")?.0, 200);
    Ok(())
}

#[tokio::test]
async fn dev_mode_marks_responses_warns_and_creates_the_demo_tenant() -> TestResult {
    let db = TestDb::create().await?;
    let migrate = run_to_exit(&["migrate"], &[(DB, &db.url)])?;
    assert!(migrate.status.success());

    let mut server = start(&["--dev-mode"], &[(DB, &db.url)])?;
    let (status, response) = get(&server.address, "localhost", "/healthz")?;
    assert_eq!(status, 200);
    assert!(
        response.contains("x-tracersaurus-dev-mode: true"),
        "{response}"
    );
    let (status, _) = get(&server.address, "evil.example.com", "/healthz")?;
    assert_eq!(status, 403, "a foreign Host is refused");

    // The startup warning is in the log.
    server.child.kill()?;
    let mut log = String::new();
    if let Some(mut stderr) = server.child.stderr.take() {
        stderr.read_to_string(&mut log)?;
    }
    let mut stdout = String::new();
    if let Some(mut out) = server.child.stdout.take() {
        out.read_to_string(&mut stdout)?;
    }
    assert!(
        (log + &stdout).contains("DEV MODE: authorization is disabled"),
        "startup warning"
    );

    // The demo tenant exists, and starting again leaves it alone.
    let list = run_to_exit(&["tenant", "list"], &[(DB, &db.url)])?;
    let listed = text(&list.stdout);
    assert_eq!(
        listed.lines().filter(|l| l.starts_with("demo\t")).count(),
        1,
        "{listed}"
    );
    let again = start(&["--dev-mode"], &[(DB, &db.url)])?;
    drop(again);
    let list = run_to_exit(&["tenant", "list"], &[(DB, &db.url)])?;
    assert_eq!(text(&list.stdout).lines().count(), 1);
    db.drop().await?;
    Ok(())
}

/// REQ-WHK-001 to 003: the real service offers webhooks for the hosts the
/// operator allows, and none without them.
#[tokio::test]
async fn webhooks_need_the_operators_hosts() -> TestResult {
    let db = TestDb::create().await?;
    let migrate = run_to_exit(&["migrate"], &[(DB, &db.url)])?;
    assert!(migrate.status.success());
    let hook =
        r#"{"name":"relay","url":"https://hooks.example.com/t/abc","events":["release.recorded"]}"#;
    let allowed = [
        (DB, db.url.as_str()),
        (
            "TRACERSAURUS_WEBHOOK_ALLOWED_HOSTS",
            "hooks.example.com,other.example.com",
        ),
        (
            "TRACERSAURUS_WEBHOOK_SIGNING_KEY",
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        ),
    ];
    for (n, env, status, marker) in [
        (1, &allowed[..1], 409, "webhooks-disabled"),
        (2, &allowed[..], 201, "whsec_"),
    ] {
        let server = start(&["--dev-mode"], env)?;
        let project = format!(r#"{{"name":"shop-{n}"}}"#);
        let (created, response) = post(&server.address, "/api/v1/projects", &project)?;
        assert_eq!(created, 201, "{response}");
        let id = response
            .split_once("\"id\":\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .ok_or("no id")?
            .0;
        let path = format!("/api/v1/projects/{id}/webhooks");
        let (answered, response) = post(&server.address, &path, hook)?;
        assert_eq!(answered, status, "{response}");
        assert!(response.contains(marker), "{response}");
        assert!(!response.contains("/t/abc"), "{response}");
    }
    db.drop().await?;
    Ok(())
}
