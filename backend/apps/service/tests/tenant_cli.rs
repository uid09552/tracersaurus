//! `tracersaurus tenant create` and `tenant list` as the operator runs them
//! (task T1.13, ADR 0015): the id on stdout, diagnostics on stderr, exit codes.
//! Needs `TRACERSAURUS_TEST_DATABASE_URL` (see `scripts/with-postgres.sh`).

use std::{
    error::Error,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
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
            "tracersaurus_cli_{}_{}",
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

fn run(args: &[&str], database_url: Option<&str>) -> Result<Output, Box<dyn Error>> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tracersaurus"));
    command
        .args(args)
        .env_clear()
        .env("USER", "operator-1")
        .stdin(Stdio::null());
    if let Some(url) = database_url {
        command.env("TRACERSAURUS_DATABASE_URL", url);
    }
    Ok(command.output()?)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn migrated(db: &TestDb) -> Result<(), Box<dyn Error>> {
    let out = run(&["migrate"], Some(&db.url))?;
    assert!(out.status.success(), "{}", text(&out.stderr));
    Ok(())
}

#[tokio::test]
async fn create_prints_only_the_id_and_audits_on_stderr() -> TestResult {
    let db = TestDb::create().await?;
    migrated(&db)?;
    let out = run(
        &["tenant", "create", "acme", "--display-name", "Acme Inc"],
        Some(&db.url),
    )?;
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    let id = stdout.trim_end_matches('\n');
    assert_eq!(id.len(), 36, "stdout is exactly the id: {stdout:?}");
    assert!(!id.contains(char::is_whitespace));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("\"tenant.created\""), "{stderr}");
    assert!(stderr.contains("\"resource\":\"tenant\""), "{stderr}");
    assert!(stderr.contains("operator-1"), "{stderr}");
    assert!(stderr.contains(id), "{stderr}");
    db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_duplicate_fails_with_exit_1_and_changes_nothing() -> TestResult {
    let db = TestDb::create().await?;
    migrated(&db)?;
    let first = run(&["tenant", "create", "acme"], Some(&db.url))?;
    assert_eq!(first.status.code(), Some(0));
    let again = run(
        &["tenant", "create", "acme", "--display-name", "X"],
        Some(&db.url),
    )?;
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(text(&again.stdout), "");
    assert!(text(&again.stderr).contains("tenant already exists"));
    let list = run(&["tenant", "list"], Some(&db.url))?;
    let listed = text(&list.stdout);
    assert_eq!(listed.lines().count(), 1, "{listed}");
    db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn reserved_and_malformed_names_are_refused_before_the_database() -> TestResult {
    // No database URL at all: the name is checked first.
    for (name, message) in [
        ("demo", "dev mode"),
        ("admin", "reserved"),
        ("_acme", "3 to 63"),
        ("a", "3 to 63"),
    ] {
        let out = run(&["tenant", "create", name], None)?;
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert_eq!(text(&out.stdout), "");
        assert!(
            text(&out.stderr).contains(message),
            "{name}: {}",
            text(&out.stderr)
        );
    }
    let long = "x".repeat(201);
    let out = run(&["tenant", "create", "acme", "--display-name", &long], None)?;
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("display name"));
    Ok(())
}

#[tokio::test]
async fn list_shows_names_ids_and_creation_times() -> TestResult {
    let db = TestDb::create().await?;
    migrated(&db)?;
    let id = text(&run(&["tenant", "create", "acme"], Some(&db.url))?.stdout);
    assert!(
        run(&["tenant", "create", "globex"], Some(&db.url))?
            .status
            .success()
    );
    let out = run(&["tenant", "list"], Some(&db.url))?;
    assert_eq!(out.status.code(), Some(0));
    let stdout = text(&out.stdout);
    let rows: Vec<Vec<&str>> = stdout.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(rows.len(), 2, "{stdout}");
    assert_eq!(rows[0][0], "acme");
    assert_eq!(rows[0][1], id.trim());
    assert!(
        rows[0][2].ends_with('Z') && rows[0][2].len() == 20,
        "{stdout}"
    );
    assert_eq!(rows[1][0], "globex");
    db.drop().await?;
    Ok(())
}

#[test]
fn without_a_database_url_the_command_says_what_to_set() -> TestResult {
    let out = run(&["tenant", "list"], None)?;
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("database_url"));
    Ok(())
}
