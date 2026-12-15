//! Drift check between the tool table in the code and `api/mcp-tools.json`
//! (task T8b.5).

use serde_json::Value;
use tracersaurus_api::mcp_contract;

const FILE: &str = include_str!("../../../../api/mcp-tools.json");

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
