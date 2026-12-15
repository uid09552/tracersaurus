//! The real binary with a database (task T1.3): `migrate` is idempotent and
//! `/readyz` follows the state of the database, while `/healthz` stays up.
//! Needs `TRACERSAURUS_TEST_DATABASE_URL` (see `scripts/with-postgres.sh`);
//! a missing variable fails the tests.

use std::{
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};

use diesel::sql_query;
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};

type TestResult = Result<(), Box<dyn Error>>;

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TestDb {
    admin_url: String,
    name: String,
    url: String,
}

impl TestDb {
    async fn create() -> Result<Self, Box<dyn Error>> {
        let admin_url = std::env::var("TRACERSAURUS_TEST_DATABASE_URL").map_err(|_| {
            "TRACERSAURUS_TEST_DATABASE_URL is not set; run the tests through \
             scripts/with-postgres.sh (make test does)"
        })?;
        let name = format!(
            "tracersaurus_svc_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let (base, _) = admin_url
            .rsplit_once('/')
            .ok_or("TRACERSAURUS_TEST_DATABASE_URL has no database name")?;
        let mut admin = AsyncPgConnection::establish(&admin_url).await?;
        // The name is generated here; DDL cannot take bind parameters.
        sql_query(format!("CREATE DATABASE {name}"))
            .execute(&mut admin)
            .await?;
        Ok(Self {
            url: format!("{base}/{name}"),
            admin_url,
            name,
        })
    }

    async fn drop(self) -> TestResult {
        let mut admin = AsyncPgConnection::establish(&self.admin_url).await?;
        sql_query(format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&mut admin)
            .await?;
        Ok(())
    }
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

fn run_to_end(args: &[&str], env: &[(&str, &str)]) -> Result<Output, Box<dyn Error>> {
    let mut child = command(args, env).spawn()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err("the command did not finish in 20 seconds".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(child.wait_with_output()?)
}

/// A running `serve` that is killed when dropped.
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

fn start_server(env: &[(&str, &str)]) -> Result<Server, Box<dyn Error>> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let address = format!("127.0.0.1:{port}");
    let mut vars = vec![("TRACERSAURUS_BIND", address.as_str())];
    vars.extend_from_slice(env);
    let child = command(&["serve"], &vars).spawn()?;
    let server = Server { child, address };
    let deadline = Instant::now() + Duration::from_secs(10);
    // Ready means a real answer, not an accepted connection.
    while get_status(&server, "/healthz").is_err() {
        if Instant::now() >= deadline {
            return Err("the server did not start listening".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(server)
}

/// Status code of `GET path`.
fn get_status(server: &Server, path: &str) -> Result<u16, Box<dyn Error>> {
    let mut stream = TcpStream::connect(&server.address)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let code = response
        .split_whitespace()
        .nth(1)
        .ok_or("no status line in the response")?;
    Ok(code.parse()?)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn migrate_without_a_database_url_fails_with_a_clear_message() -> TestResult {
    let output = run_to_end(&["migrate"], &[])?;
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("database_url"), "{stderr}");
    Ok(())
}

#[test]
fn migrate_does_not_leak_the_password_when_the_database_is_down() -> TestResult {
    let output = run_to_end(
        &["migrate"],
        &[(
            "TRACERSAURUS_DATABASE_URL",
            "postgres://app:hunter2@127.0.0.1:1/none",
        )],
    )?;
    assert_eq!(output.status.code(), Some(1));
    let all = format!("{}{}", text(&output.stdout), text(&output.stderr));
    assert!(!all.contains("hunter2"), "{all}");
    assert!(all.contains("cannot connect"), "{all}");
    Ok(())
}

#[tokio::test]
async fn migrate_is_idempotent() -> TestResult {
    let database = TestDb::create().await?;
    let env = [("TRACERSAURUS_DATABASE_URL", database.url.as_str())];

    let first = run_to_end(&["migrate"], &env)?;
    let second = run_to_end(&["migrate"], &env)?;

    assert!(first.status.success(), "{}", text(&first.stderr));
    assert!(
        text(&first.stdout).contains("applied "),
        "{}",
        text(&first.stdout)
    );
    assert!(second.status.success(), "{}", text(&second.stderr));
    assert!(text(&second.stdout).contains("up to date"));
    database.drop().await
}

#[tokio::test]
async fn readyz_follows_the_database_and_healthz_stays_up() -> TestResult {
    let database = TestDb::create().await?;
    let env = [("TRACERSAURUS_DATABASE_URL", database.url.as_str())];
    let server = start_server(&env)?;

    assert_eq!(get_status(&server, "/healthz")?, 200);
    assert_eq!(get_status(&server, "/readyz")?, 503, "not migrated yet");

    let migrated = run_to_end(&["migrate"], &env)?;
    assert!(migrated.status.success());
    assert_eq!(get_status(&server, "/readyz")?, 200, "migrated");
    assert_eq!(get_status(&server, "/healthz")?, 200);

    drop(server);
    database.drop().await
}

#[test]
fn readyz_is_unavailable_when_the_database_is_down() -> TestResult {
    let server = start_server(&[
        (
            "TRACERSAURUS_DATABASE_URL",
            "postgres://app:secret@127.0.0.1:1/none",
        ),
        ("TRACERSAURUS_DB_CONNECT_TIMEOUT_SECS", "1"),
    ])?;
    assert_eq!(get_status(&server, "/readyz")?, 503);
    assert_eq!(get_status(&server, "/healthz")?, 200);
    Ok(())
}

#[test]
fn readyz_is_unavailable_when_no_database_is_configured() -> TestResult {
    let server = start_server(&[])?;
    assert_eq!(get_status(&server, "/readyz")?, 503);
    assert_eq!(get_status(&server, "/healthz")?, 200);
    Ok(())
}
