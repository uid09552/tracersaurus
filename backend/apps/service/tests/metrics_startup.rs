//! The metrics listener of the real binary (task T1.9): off by default, on its
//! own address when configured, and never on the public port.

use std::{
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

type TestResult = Result<(), Box<dyn Error>>;

struct Server {
    child: Child,
    public: String,
    metrics: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_address() -> Result<String, Box<dyn Error>> {
    Ok(format!(
        "127.0.0.1:{}",
        TcpListener::bind("127.0.0.1:0")?.local_addr()?.port()
    ))
}

fn wait_listening(address: &str) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect(address).is_err() {
        if Instant::now() >= deadline {
            return Err(format!("nothing listens on {address}").into());
        }
        sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn start(extra: &[(&str, &str)], with_metrics: bool) -> Result<Server, Box<dyn Error>> {
    let public = free_address()?;
    let metrics = free_address()?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_tracersaurus"));
    command
        .arg("serve")
        .env_clear()
        .env("TRACERSAURUS_BIND", &public)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if with_metrics {
        command.env("TRACERSAURUS_METRICS_BIND", &metrics);
    }
    for (key, value) in extra {
        command.env(key, value);
    }
    let child = command.spawn()?;
    let server = Server {
        child,
        public,
        metrics,
    };
    wait_listening(&server.public)?;
    if with_metrics {
        wait_listening(&server.metrics)?;
    }
    Ok(server)
}

/// Status line code and body of `GET path`.
fn get(address: &str, path: &str) -> Result<(u16, String), Box<dyn Error>> {
    let mut stream = TcpStream::connect(address)?;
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
        .ok_or("no status line")?
        .parse()?;
    Ok((code, response))
}

/// `get`, tried again for a short time: the worker starts its metrics listener first, and a
/// request in the first moments can be reset while the worker is still starting.
fn get_when_ready(address: &str, path: &str) -> Result<(u16, String), Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match get(address, path) {
            Ok(answer) => return Ok(answer),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => sleep(Duration::from_millis(50)),
        }
    }
}

#[test]
fn metrics_are_off_unless_configured() -> TestResult {
    let server = start(&[], false)?;
    assert_eq!(get_when_ready(&server.public, "/metrics")?.0, 404);
    assert!(
        TcpStream::connect(&server.metrics).is_err(),
        "nothing may listen there"
    );
    Ok(())
}

#[test]
fn metrics_are_served_on_their_own_address_and_count_requests() -> TestResult {
    let server = start(&[], true)?;
    assert_eq!(get_when_ready(&server.public, "/healthz")?.0, 200);
    assert_eq!(get_when_ready(&server.public, "/no/such/path")?.0, 404);

    assert_eq!(
        get_when_ready(&server.public, "/metrics")?.0,
        404,
        "never on the public port"
    );
    let (status, body) = get_when_ready(&server.metrics, "/metrics")?;
    assert_eq!(status, 200);
    assert!(
        body.contains(r#"route="/healthz",status="200"} 1"#),
        "{body}"
    );
    // The unknown path and the /metrics probe on the public port are both unmatched.
    assert!(
        body.contains(r#"route="unmatched",status="404"} 2"#),
        "{body}"
    );
    assert!(!body.contains("/no/such/path"), "{body}");
    Ok(())
}

#[test]
fn pool_saturation_is_exported_when_a_database_is_configured() -> TestResult {
    let server = start(
        &[(
            "TRACERSAURUS_DATABASE_URL",
            "postgres://app:secret@127.0.0.1:1/none",
        )],
        true,
    )?;
    let (_, body) = get_when_ready(&server.metrics, "/metrics")?;
    for name in [
        "db_pool_connections",
        "db_pool_in_use",
        "db_pool_max",
        "db_pool_saturation",
    ] {
        assert!(
            body.contains(&format!("# TYPE {name} gauge")),
            "{name}: {body}"
        );
    }
    assert!(!body.contains("secret"), "{body}");
    Ok(())
}

#[test]
fn the_worker_exports_its_counters_on_the_metrics_address() -> TestResult {
    let metrics = free_address()?;
    let child = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .arg("worker")
        .env_clear()
        .env(
            "TRACERSAURUS_DATABASE_URL",
            "postgres://app:secret@127.0.0.1:1/none",
        )
        .env("TRACERSAURUS_METRICS_BIND", &metrics)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _guard = Server {
        child,
        public: String::new(),
        metrics: metrics.clone(),
    };
    wait_listening(&metrics)?;
    let (status, body) = get_when_ready(&metrics, "/metrics")?;
    assert_eq!(status, 200);
    for name in [
        "worker_jobs_parsed_total 0",
        "worker_jobs_rejected_total 0",
        "worker_jobs_retried_total 0",
        "worker_jobs_failed_total 0",
        "db_pool_max",
    ] {
        assert!(body.contains(name), "{name} is missing: {body}");
    }
    Ok(())
}
