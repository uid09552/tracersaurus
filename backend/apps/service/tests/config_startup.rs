//! Startup behavior of the real binary: invalid configuration stops it with a
//! clear message and a non-zero exit (task T1.2). Every case runs with a
//! timeout, so a binary that wrongly starts serving fails the test instead of
//! hanging it.

use std::{
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

struct Run {
    exited: bool,
    success: bool,
    code: Option<i32>,
    stderr: String,
}

fn run(args: &[&str], env: &[(&str, &str)]) -> io::Result<Run> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tracersaurus"));
    command
        .args(args)
        .env_clear()
        .env("TRACERSAURUS_BIND", "127.0.0.1:0")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            break None;
        }
        sleep(Duration::from_millis(20));
    };
    if status.is_none() {
        child.kill()?;
        child.wait()?;
    }
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("stderr is piped"))?
        .read_to_string(&mut stderr)?;
    Ok(Run {
        exited: status.is_some(),
        success: status.is_some_and(|status| status.success()),
        code: status.and_then(|status| status.code()),
        stderr,
    })
}

fn temp_file(name: &str, text: &str) -> io::Result<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(format!("{}-{name}", std::process::id()));
    std::fs::write(&path, text)?;
    Ok(path)
}

#[test]
fn an_invalid_value_stops_the_start_with_a_clear_message() -> io::Result<()> {
    let result = run(&["serve"], &[("TRACERSAURUS_DB_POOL_SIZE", "0")])?;
    assert!(result.exited, "the binary kept running: {}", result.stderr);
    assert!(!result.success);
    assert_eq!(result.code, Some(1));
    assert!(
        result.stderr.contains("invalid configuration"),
        "{}",
        result.stderr
    );
    assert!(result.stderr.contains("db_pool_size"), "{}", result.stderr);
    Ok(())
}

#[test]
fn every_problem_is_listed() -> io::Result<()> {
    let result = run(
        &["serve"],
        &[
            ("TRACERSAURUS_DB_POOL_SIZE", "0"),
            ("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "0"),
        ],
    )?;
    assert!(result.exited && !result.success, "{}", result.stderr);
    assert!(result.stderr.contains("db_pool_size"), "{}", result.stderr);
    assert!(
        result.stderr.contains("request_timeout_secs"),
        "{}",
        result.stderr
    );
    Ok(())
}

#[test]
fn a_rejected_database_url_never_reaches_the_output() -> io::Result<()> {
    let result = run(
        &["serve"],
        &[("TRACERSAURUS_DATABASE_URL", "mysql://admin:hunter2@db/app")],
    )?;
    assert!(result.exited && !result.success, "{}", result.stderr);
    assert!(result.stderr.contains("database_url"), "{}", result.stderr);
    assert!(!result.stderr.contains("hunter2"), "{}", result.stderr);
    Ok(())
}

#[test]
fn a_missing_configuration_file_stops_the_start() -> io::Result<()> {
    let result = run(
        &["serve", "--config", "/nonexistent/tracersaurus.toml"],
        &[],
    )?;
    assert!(result.exited && !result.success, "{}", result.stderr);
    assert!(
        result.stderr.contains("/nonexistent/tracersaurus.toml"),
        "{}",
        result.stderr
    );
    Ok(())
}

#[test]
fn the_configuration_file_can_come_from_the_environment() -> io::Result<()> {
    let result = run(
        &["serve"],
        &[("TRACERSAURUS_CONFIG", "/nonexistent/tracersaurus.toml")],
    )?;
    assert!(result.exited && !result.success, "{}", result.stderr);
    assert!(
        result.stderr.contains("/nonexistent/tracersaurus.toml"),
        "{}",
        result.stderr
    );
    Ok(())
}

#[test]
fn dev_mode_in_the_file_stops_the_start() -> io::Result<()> {
    let path = temp_file("dev-mode.toml", "dev_mode = true\n")?;
    let result = run(
        &["serve", "--config", path.to_str().expect("utf-8 path")],
        &[],
    )?;
    assert!(result.exited && !result.success, "{}", result.stderr);
    assert!(result.stderr.contains("dev_mode"), "{}", result.stderr);
    Ok(())
}

#[test]
fn a_valid_flag_replaces_an_invalid_file_and_environment_value() -> io::Result<()> {
    // The file and the environment both set an invalid timeout; the flag has
    // the last word, so the start succeeds and the server keeps running.
    let path = temp_file("timeout.toml", "request_timeout_secs = 0\n")?;
    let result = run(
        &[
            "serve",
            "--config",
            path.to_str().expect("utf-8 path"),
            "--request-timeout-secs",
            "20",
        ],
        &[("TRACERSAURUS_REQUEST_TIMEOUT_SECS", "0")],
    )?;
    assert!(
        !result.exited,
        "the server should keep running; it exited with {:?}: {}",
        result.code, result.stderr
    );
    Ok(())
}

#[test]
fn a_valid_configuration_starts_the_server() -> io::Result<()> {
    let result = run(&["serve"], &[("TRACERSAURUS_DEV_MODE", "true")])?;
    assert!(
        !result.exited,
        "the server should keep running; it exited with {:?}: {}",
        result.code, result.stderr
    );
    Ok(())
}

/// REQ-WHK-003: allowed hosts without a usable signing key stop the start, and
/// the key is not repeated.
#[test]
fn webhook_hosts_without_a_signing_key_stop_the_start() -> io::Result<()> {
    for command in ["serve", "worker"] {
        for key in ["", "dG9vIHNob3J0"] {
            let result = run(
                &[command],
                &[
                    ("TRACERSAURUS_WEBHOOK_ALLOWED_HOSTS", "hooks.example.com"),
                    ("TRACERSAURUS_WEBHOOK_SIGNING_KEY", key),
                ],
            )?;
            assert!(result.exited, "the binary kept running: {}", result.stderr);
            assert_eq!(result.code, Some(1), "{command}");
            assert!(
                result.stderr.contains("webhook_signing_key"),
                "{}",
                result.stderr
            );
            assert!(!result.stderr.contains("dG9v"), "{}", result.stderr);
        }
    }
    Ok(())
}
