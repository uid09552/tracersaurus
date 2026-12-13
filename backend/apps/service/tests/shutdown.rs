//! SIGTERM stops the real binary cleanly (task T1.6). The drain deadline for
//! requests that never finish is tested in `server.rs`, where a handler can
//! be made slow.

use std::{
    error::Error,
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type TestResult = Result<(), Box<dyn Error>>;

fn start(grace: &str) -> Result<(std::process::Child, String), Box<dyn Error>> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let address = format!("127.0.0.1:{port}");
    let child = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .arg("serve")
        .env_clear()
        .env("TRACERSAURUS_BIND", &address)
        .env("TRACERSAURUS_SHUTDOWN_GRACE_SECS", grace)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect(&address).is_err() {
        if Instant::now() >= deadline {
            return Err("the server did not start listening".into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok((child, address))
}

fn terminate(child: &std::process::Child) -> TestResult {
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()?;
    assert!(status.success(), "kill failed");
    Ok(())
}

fn wait_for_exit(
    child: &mut std::process::Child,
    within: Duration,
) -> Result<Option<std::process::ExitStatus>, Box<dyn Error>> {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        sleep(Duration::from_millis(20));
    }
    Ok(None)
}

#[test]
fn an_idle_server_stops_at_once_on_sigterm() -> TestResult {
    let (mut child, _address) = start("20")?;
    terminate(&child)?;
    let status = wait_for_exit(&mut child, Duration::from_secs(5))?;
    if status.is_none() {
        child.kill()?;
        child.wait()?;
    }
    assert!(
        status.is_some_and(|s| s.success()),
        "must exit 0 on SIGTERM"
    );
    Ok(())
}
