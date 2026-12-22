//! Drift check between the tool table in the code and `api/mcp-tools.json`
//! (task T8b.5).

use serde_json::Value;
use tracersaurus_api::mcp_contract;

const SPEC: &str = include_str!("../../../../api/openapi.yaml");
const FILE: &str = include_str!("../../../../api/mcp-tools.json");

#[test]
fn sprint_tools_have_the_expected_roles() {
    let contract = mcp_contract();
    let tools = contract["tools"].as_array().expect("tools");
    let read = tools
        .iter()
        .find(|tool| tool["name"] == "get_sprint_schedule")
        .expect("sprint read tool");
    let write = tools
        .iter()
        .find(|tool| tool["name"] == "change_sprint_schedule")
        .expect("sprint write tool");
    assert_eq!(read["requiredRole"], "viewer");
    assert_eq!(write["requiredRole"], "user");
    assert_eq!(
        write["inputSchema"]["properties"]["body"]["oneOf"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
}

#[test]
fn the_tool_contract_file_matches_the_code() -> Result<(), Box<dyn std::error::Error>> {
    let file: Value = serde_json::from_str(FILE)?;
    assert_eq!(
        file,
        mcp_contract(),
        "api/mcp-tools.json and the tools in mcp.rs differ"
    );
    Ok(())
}

#[test]
fn every_tool_names_its_role_and_operation() {
    let contract = mcp_contract();
    let tools = contract["tools"].as_array().cloned().unwrap_or_default();
    assert!(!tools.is_empty());
    for tool in tools {
        assert!(matches!(
            tool["requiredRole"].as_str(),
            Some("viewer" | "user")
        ));
        assert_eq!(
            tool["requiredRole"] == "viewer",
            tool["annotations"]["readOnlyHint"] == true,
            "{}",
            tool["name"]
        );
        assert!(tool["rest"].as_str().is_some_and(|r| r.contains(" /")));
    }
}

/// Each tool is one REST operation of the specification, with the same
/// roles: a tool can neither reach more than REST nor be open to a role that
/// REST denies (task T8b.8: the REST cross-tenant harness covers it).
#[test]
fn every_tool_is_a_spec_operation_with_the_same_roles() -> Result<(), Box<dyn std::error::Error>> {
    let spec: Value = serde_norway::from_str(SPEC)?;
    for tool in mcp_contract()["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let rest = tool["rest"].as_str().unwrap_or_default();
        let (method, path) = rest.split_once(' ').ok_or("rest has no method")?;
        let operation = &spec["paths"][path][method.to_lowercase()];
        assert!(
            operation.is_object(),
            "{}: {rest} is not in the spec",
            tool["name"]
        );
        let roles: Vec<&str> = operation["x-roles"]
            .as_array()
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let needed = tool["requiredRole"].as_str().unwrap_or_default();
        // The weakest role the operation allows must be the tool's.
        let weakest = if roles.contains(&"viewer") {
            "viewer"
        } else {
            "user"
        };
        assert_eq!(weakest, needed, "{}: roles {roles:?}", tool["name"]);
    }
    Ok(())
}

/// The input schemas carry the fields of the REST contract (task T8b.5), not
/// a bare object: a client can see what a body or a filter looks like.
#[test]
fn input_schemas_come_from_the_rest_contract() {
    let contract = mcp_contract();
    let tools = contract["tools"].as_array().cloned().unwrap_or_default();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .cloned()
            .unwrap_or_default()
    };
    let body = &tool("create_project")["inputSchema"]["properties"]["body"];
    assert!(body["properties"]["name"].is_object(), "{body}");
    let limit = &tool("list_projects")["inputSchema"]["properties"]["limit"];
    assert_eq!(limit["type"], "integer", "{limit}");
    // No `$ref` is left, and no JSON body is a bare object.
    assert!(!contract.to_string().contains("$ref"));
    for t in &tools {
        let body = &t["inputSchema"]["properties"]["body"];
        if body.is_object() {
            assert!(
                body["properties"].is_object()
                    || body["oneOf"].is_array()
                    || body["allOf"].is_array(),
                "{}: body has no fields: {body}",
                t["name"]
            );
        }
    }
}
