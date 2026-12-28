//! An archived project is read-only (REQ-PROJ-011, #258): every write below it
//! is 409 over REST and MCP, changes nothing, and works again after a restore.
//! Runs the real binary in dev mode on a real database. Needs
//! `TRACERSAURUS_TEST_DATABASE_URL`.

mod common;

use std::{
    collections::BTreeSet,
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use common::{TestDb, TestResult};
use serde_json::{Value, json};

const SPEC: &str = include_str!("../../../../api/openapi.yaml");
const TOOLS: &str = include_str!("../../../../api/mcp-tools.json");
/// Writes that are not below a project, and the ones that stay possible.
const NOT_BELOW_A_PROJECT: [&str; 6] = [
    "createProject",
    "updateProject",
    "deleteProject",
    "updatePackageTags",
    "createApiKey",
    "revokeApiKey",
];
const JSON: &str = "application/json";
const BOM: &str = r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[]}"#;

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

struct Reply {
    status: u16,
    etag: String,
    body: Value,
}

impl Server {
    fn start(database_url: &str) -> Result<Self, Box<dyn Error>> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let address = format!("127.0.0.1:{port}");
        let child = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
            .args(["serve", "--dev-mode", "--bind", &address])
            .env_clear()
            .env("TRACERSAURUS_DATABASE_URL", database_url)
            .env("TRACERSAURUS_WEBHOOK_ALLOWED_HOSTS", "hooks.example.com")
            .env(
                "TRACERSAURUS_WEBHOOK_SIGNING_KEY",
                "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let server = Self { child, address };
        let deadline = Instant::now() + Duration::from_secs(10);
        while server.send("GET", "/healthz", JSON, "", &[]).is_err() {
            if Instant::now() >= deadline {
                return Err("the server did not start".into());
            }
            sleep(Duration::from_millis(20));
        }
        Ok(server)
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        content_type: &str,
        body: &str,
        extra: &[(&str, &str)],
    ) -> Result<Reply, Box<dyn Error>> {
        let mut stream = TcpStream::connect(&self.address)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n",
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
        let (head, text) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        let etag = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("etag"))
            .map(|(_, value)| value.trim().to_owned())
            .unwrap_or_default();
        Ok(Reply {
            status,
            etag,
            body: serde_json::from_str(text).unwrap_or(Value::Null),
        })
    }

    fn get(&self, path: &str) -> Result<Reply, Box<dyn Error>> {
        let reply = self.send("GET", &format!("/api/v1{path}"), JSON, "", &[])?;
        assert_eq!(reply.status, 200, "GET {path}: {}", reply.body);
        Ok(reply)
    }

    /// A seeding write, which must succeed.
    fn seed(&self, method: &str, path: &str, body: &Value) -> Result<Value, Box<dyn Error>> {
        let reply = self.send(
            method,
            &format!("/api/v1{path}"),
            JSON,
            &body.to_string(),
            &[("idempotency-key", path.get(..64).unwrap_or(path))],
        )?;
        assert!(
            reply.status < 300,
            "{method} {path}: {} {}",
            reply.status,
            reply.body
        );
        Ok(reply.body)
    }

    fn tool(&self, name: &str, arguments: &Value) -> Result<Value, Box<dyn Error>> {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        let reply = self.send(
            "POST",
            "/mcp",
            JSON,
            &message.to_string(),
            &[("accept", JSON)],
        )?;
        assert_eq!(reply.status, 200, "{name}: {}", reply.body);
        Ok(reply.body)
    }
}

fn id(value: &Value) -> Result<String, Box<dyn Error>> {
    Ok(value["id"]
        .as_str()
        .ok_or_else(|| format!("no id: {value}"))?
        .to_owned())
}

/// One write below the project, as REST and (if it has a tool) as MCP.
struct Write_ {
    operation: &'static str,
    method: &'static str,
    path: String,
    content_type: &'static str,
    body: String,
    /// Where the current `ETag` is read from.
    etag_of: Option<String>,
    tool: Option<(&'static str, Value)>,
}

fn op(operation: &'static str, method: &'static str, path: String, body: Option<Value>) -> Write_ {
    Write_ {
        operation,
        method,
        path,
        content_type: JSON,
        body: body.map(|b| b.to_string()).unwrap_or_default(),
        etag_of: None,
        tool: None,
    }
}

impl Write_ {
    fn matching(mut self, etag_of: &str) -> Self {
        self.etag_of = Some(etag_of.to_owned());
        self
    }

    fn mcp(mut self, name: &'static str, arguments: Value) -> Self {
        self.tool = Some((name, arguments));
        self
    }

    fn rest(&self, server: &Server) -> Result<Reply, Box<dyn Error>> {
        let etag = match &self.etag_of {
            Some(path) => server.get(path)?.etag,
            None => String::new(),
        };
        let mut headers = vec![("idempotency-key", self.operation)];
        if !etag.is_empty() {
            headers.push(("if-match", etag.as_str()));
        }
        server.send(
            self.method,
            &format!("/api/v1{}", self.path),
            self.content_type,
            &self.body,
            &headers,
        )
    }

    fn call_tool(&self, server: &Server) -> Result<Option<(&str, Value)>, Box<dyn Error>> {
        let Some((name, arguments)) = &self.tool else {
            return Ok(None);
        };
        let mut arguments = arguments.clone();
        if let Some(path) = &self.etag_of {
            arguments["etag"] = json!(server.get(path)?.etag);
        }
        Ok(Some((name, server.tool(name, &arguments)?)))
    }
}

struct Seeded {
    project: String,
    /// What a caller can read of the project, to see that nothing changed.
    reads: Vec<String>,
    writes: Vec<Write_>,
}

fn seed(server: &Server) -> Result<Seeded, Box<dyn Error>> {
    let project = id(&server.seed(
        "POST",
        "/projects",
        &json!({"name": "legacy", "stages": ["int", "prod"]}),
    )?)?;
    let p = format!("/projects/{project}");
    let stages = server.get(&format!("{p}/stages"))?.body;
    let int = id(&stages["items"][0])?;
    let prod = id(&stages["items"][1])?;
    let service_of = |name: &str| -> Result<(String, String), Box<dyn Error>> {
        let service =
            id(&server.seed("POST", &format!("{p}/services"), &json!({"name": name}))?)?;
        let version = id(&server.seed(
            "PUT",
            &format!("/services/{service}/versions/1.0.0"),
            &json!({}),
        )?)?;
        Ok((service, version))
    };
    let (service, version) = service_of("api")?;
    let (_, web_version) = service_of("web")?;
    let s = format!("/services/{service}");
    let v = format!("/service-versions/{version}");
    let dependency = id(&server.seed(
        "POST",
        &format!("{v}/dependencies"),
        &json!({"target": {"kind": "package", "purl": "pkg:npm/left@1.0.0"}}),
    )?)?;
    let train = id(&server.seed(
        "PUT",
        &format!("{p}/trains/t1"),
        &json!({"startDate": "2027-02-01", "endDate": "2027-02-28"}),
    )?)?;
    let t = format!("/trains/{train}");
    server.seed("PUT", &format!("{t}/members/{version}"), &json!({}))?;
    server.seed(
        "PUT",
        &format!("{t}/milestones/m1"),
        &json!({"plannedDate": "2027-02-10"}),
    )?;
    let webhook = server.seed(
        "POST",
        &format!("{p}/webhooks"),
        &json!({"name": "hook", "url": "https://hooks.example.com/a", "events": ["release.recorded"]}),
    )?;
    let w = format!(
        "/webhooks/{}",
        id(&webhook["webhook"]).or_else(|_| id(&webhook))?
    );
    let sprints = format!("{p}/sprint-schedule");
    let empty = server.get(&sprints)?.etag;
    let made = server.send(
        "PUT",
        &format!("/api/v1{sprints}"),
        JSON,
        r#"{"action":"create","startDate":"2027-01-04","startNumber":1,"cycleWeeks":2,"months":3}"#,
        &[("if-match", &empty)],
    )?;
    assert_eq!(made.status, 200, "{}", made.body);
    let rules = format!("{s}/stage-rules");

    let release =
        json!({"project": "legacy", "service": "api", "version": "3.0.0", "stage": "prod"});
    let event = json!({"stageId": int, "kind": "planned", "plannedDate": "2027-03-01"});
    let package = json!({"target": {"kind": "package", "purl": "pkg:npm/right@1.0.0"}});
    let writes = vec![
        op(
            "reorderStages",
            "PUT",
            format!("{p}/stage-order"),
            Some(json!({"stageIds": [prod, int]})),
        )
        .mcp(
            "reorder_stages",
            json!({"projectId": project, "body": {"stageIds": [int, prod]}}),
        ),
        op(
            "createStage",
            "POST",
            format!("{p}/stages"),
            Some(json!({"name": "qa"})),
        )
        .mcp(
            "create_stage",
            json!({"projectId": project, "body": {"name": "uat"}}),
        ),
        op(
            "updateStage",
            "PATCH",
            format!("{p}/stages/{int}"),
            Some(json!({"name": "dev"})),
        )
        .mcp(
            "update_stage",
            json!({"projectId": project, "stageId": int, "body": {"name": "integration"}}),
        ),
        op(
            "createService",
            "POST",
            format!("{p}/services"),
            Some(json!({"name": "batch"})),
        )
        .mcp(
            "create_service",
            json!({"projectId": project, "body": {"name": "cron"}}),
        ),
        op(
            "updateService",
            "PATCH",
            s.clone(),
            Some(json!({"description": "rest"})),
        )
        .matching(&s)
        .mcp(
            "update_service",
            json!({"serviceId": service, "body": {"description": "mcp"}}),
        ),
        op(
            "setStageRules",
            "PUT",
            rules.clone(),
            Some(json!({"items": [{"stageId": int, "requirement": "optional"}]})),
        )
        .matching(&rules)
        .mcp(
            "set_stage_rules",
            json!({"serviceId": service, "body": {"items": []}}),
        ),
        op(
            "putServiceVersion",
            "PUT",
            format!("{s}/versions/2.0.0"),
            Some(json!({})),
        )
        .mcp(
            "put_service_version",
            json!({"serviceId": service, "version": "2.1.0", "body": {}}),
        ),
        op(
            "registerRelease",
            "POST",
            "/releases".to_owned(),
            Some(release.clone()),
        )
        .mcp("register_release", json!({"body": release})),
        op(
            "updateServiceVersion",
            "PATCH",
            v.clone(),
            Some(json!({"releaseNotes": "rest"})),
        )
        .matching(&v)
        .mcp(
            "update_service_version",
            json!({"serviceVersionId": version, "body": {"releaseNotes": "mcp"}}),
        ),
        op(
            "recordStageEvent",
            "POST",
            format!("{v}/stage-events"),
            Some(event.clone()),
        )
        .mcp(
            "record_stage_event",
            json!({"serviceVersionId": version, "idempotencyKey": "mcp-event-1",
                "body": {"stageId": prod, "kind": "planned", "plannedDate": "2027-03-02"}}),
        ),
        op(
            "addDependency",
            "POST",
            format!("{v}/dependencies"),
            Some(package.clone()),
        )
        .mcp(
            "add_dependency",
            json!({"serviceVersionId": version,
                "body": {"target": {"kind": "package", "purl": "pkg:npm/up@1.0.0"}}}),
        ),
        op(
            "removeDependency",
            "DELETE",
            format!("{v}/dependencies/{dependency}"),
            None,
        )
        .mcp(
            "remove_dependency",
            json!({"serviceVersionId": version, "dependencyId": dependency}),
        ),
        Write_ {
            content_type: "application/vnd.cyclonedx+json",
            body: BOM.to_owned(),
            ..op("uploadSbom", "POST", format!("{v}/sboms"), None)
        }
        .mcp(
            "upload_sbom",
            json!({"serviceVersionId": version, "format": "cyclonedx", "content": BOM}),
        ),
        op(
            "putTrain",
            "PUT",
            format!("{p}/trains/t2"),
            Some(json!({"startDate": "2027-03-01", "endDate": "2027-03-31"})),
        )
        .mcp(
            "put_train",
            json!({"projectId": project, "name": "t3",
                "body": {"startDate": "2027-04-01", "endDate": "2027-04-30"}}),
        ),
        op(
            "updateTrain",
            "PATCH",
            t.clone(),
            Some(json!({"description": "rest"})),
        )
        .matching(&t)
        .mcp(
            "update_train",
            json!({"trainId": train, "body": {"description": "mcp"}}),
        ),
        op(
            "addTrainMember",
            "PUT",
            format!("{t}/members/{web_version}"),
            None,
        )
        .mcp(
            "add_train_member",
            json!({"trainId": train, "serviceVersionId": web_version}),
        ),
        op(
            "removeTrainMember",
            "DELETE",
            format!("{t}/members/{version}"),
            None,
        )
        .mcp(
            "remove_train_member",
            json!({"trainId": train, "serviceVersionId": version}),
        ),
        op(
            "putMilestone",
            "PUT",
            format!("{t}/milestones/m2"),
            Some(json!({"plannedDate": "2027-02-11"})),
        )
        .mcp(
            "put_milestone",
            json!({"trainId": train, "name": "m3", "body": {"plannedDate": "2027-02-12"}}),
        ),
        op(
            "recordMilestoneReached",
            "POST",
            format!("{t}/milestones/m1/reached"),
            Some(json!({})),
        )
        .mcp(
            "record_milestone_reached",
            json!({"trainId": train, "name": "m1", "body": {}}),
        ),
        op(
            "deleteMilestone",
            "DELETE",
            format!("{t}/milestones/m1"),
            None,
        )
        .mcp("delete_milestone", json!({"trainId": train, "name": "m1"})),
        op(
            "changeSprintSchedule",
            "PUT",
            sprints.clone(),
            Some(json!({"action": "extend", "endExclusive": "2027-10-04"})),
        )
        .matching(&sprints)
        .mcp(
            "change_sprint_schedule",
            json!({"projectId": project,
                "body": {"action": "extend", "end_exclusive": "2027-12-06"}}),
        ),
        op(
            "createWebhook",
            "POST",
            format!("{p}/webhooks"),
            Some(
                json!({"name": "other", "url": "https://hooks.example.com/b", "events": ["release.recorded"]}),
            ),
        ),
        op(
            "updateWebhook",
            "PATCH",
            w.clone(),
            Some(json!({"active": false})),
        )
        .matching(&w),
        op("deleteWebhook", "DELETE", w.clone(), None),
    ];
    let reads = vec![
        format!("{p}/stages?includeArchived=true"),
        format!("{p}/services"),
        format!("{p}/trains"),
        format!("{p}/webhooks"),
        format!("{t}/members"),
        format!("{t}/milestones"),
        format!("{s}/versions"),
        format!("{v}/dependencies"),
        format!("{v}/sboms"),
        format!("{v}/stage-events"),
        rules,
        sprints,
        s,
        v,
        t,
    ];
    Ok(Seeded {
        project,
        reads,
        writes,
    })
}

/// The `operationId` of every write in the contract.
fn write_operations() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut writing = false;
    for line in SPEC.lines() {
        if let Some(method) = line.strip_prefix("    ").and_then(|l| l.strip_suffix(':'))
            && !method.starts_with(' ')
        {
            writing = matches!(method, "post" | "put" | "patch" | "delete");
        }
        if writing && let Some(id) = line.strip_prefix("      operationId: ") {
            found.insert(id.to_owned());
        }
    }
    found
}

fn archive(server: &Server, project: &str, archived: bool) -> TestResult {
    let path = format!("/projects/{project}");
    let etag = server.get(&path)?.etag;
    let reply = server.send(
        "PATCH",
        &format!("/api/v1{path}"),
        JSON,
        &json!({"archived": archived}).to_string(),
        &[("if-match", &etag)],
    )?;
    assert_eq!(reply.status, 200, "{}", reply.body);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_write_below_an_archived_project_is_refused_until_it_is_restored() -> TestResult {
    let db = TestDb::create().await?;
    let migrated = Command::new(env!("CARGO_BIN_EXE_tracersaurus"))
        .arg("migrate")
        .env_clear()
        .env("TRACERSAURUS_DATABASE_URL", &db.url)
        .output()?;
    assert!(migrated.status.success());
    let server = Server::start(&db.url)?;
    let Seeded {
        project,
        reads,
        writes,
    } = seed(&server)?;

    let covered: BTreeSet<String> = writes.iter().map(|w| w.operation.to_owned()).collect();
    let mut wanted = write_operations();
    wanted.retain(|o| !NOT_BELOW_A_PROJECT.contains(&o.as_str()));
    assert_eq!(covered, wanted, "every write below a project is probed");
    let tools: Value = serde_json::from_str(TOOLS)?;
    let tools: BTreeSet<&str> = tools["tools"]
        .as_array()
        .ok_or("tools")?
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == false)
        .filter_map(|t| t["name"].as_str())
        .filter(|n| !["create_project", "update_project", "update_package_tags"].contains(n))
        .collect();
    let called: BTreeSet<&str> = writes
        .iter()
        .filter_map(|w| w.tool.as_ref().map(|(name, _)| *name))
        .collect();
    assert_eq!(called, tools, "every write tool below a project is probed");

    archive(&server, &project, true)?;
    let read_all = || -> Result<Vec<Value>, Box<dyn Error>> {
        reads
            .iter()
            .map(|path| Ok(server.get(path)?.body))
            .collect()
    };
    let before = read_all()?;
    let mut accepted = Vec::new();
    let refusal = "the project is archived; restore it first";
    for write in &writes {
        let reply = write.rest(&server)?;
        if reply.status != 409 || reply.body["detail"] != refusal {
            accepted.push(format!(
                "{}: {} {}",
                write.operation, reply.status, reply.body
            ));
        }
        if let Some((name, answer)) = write.call_tool(&server)?
            && (answer["result"]["structuredContent"]["status"] != 409
                || !answer.to_string().contains(refusal))
        {
            accepted.push(format!("{name}: {answer}"));
        }
    }
    assert!(accepted.is_empty(), "not refused:\n{}", accepted.join("\n"));
    assert_eq!(read_all()?, before, "a refused write changed something");

    archive(&server, &project, false)?;
    let mut refused = Vec::new();
    for write in &writes {
        let reply = write.rest(&server)?;
        if reply.status >= 300 {
            refused.push(format!(
                "{}: {} {}",
                write.operation, reply.status, reply.body
            ));
        }
    }
    assert!(
        refused.is_empty(),
        "refused after a restore:\n{}",
        refused.join("\n")
    );
    drop(server);
    db.drop().await?;
    Ok(())
}
