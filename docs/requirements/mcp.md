# Requirements: MCP server (MCP)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/mcp.feature](features/mcp.feature)
* Sources: README "MCP server", [ADR 0009](../decisions/0009-mcp-adapter.md) (proposed), [auth design](../designs/auth-rbac-mcp.md) section 7

| ID | Requirement |
| --- | --- |
| REQ-MCP-001 | An MCP client connects over streamable HTTP at `/mcp` with a JWT or an API key; without valid credentials it is rejected like REST (401). |
| REQ-MCP-002 | Each tool calls the same use case as its REST operation and returns the same data for the same caller. |
| REQ-MCP-003 | A `viewer` sees only read tools in the tool list; calling a write tool as `viewer` returns an error and changes nothing. A `user` sees read and write tools. |
| REQ-MCP-004 | Tools follow tenant isolation: an ID from another tenant is not found. |
| REQ-MCP-005 | Free text written by people or pipelines (release notes, tags, descriptions, SBOM fields) is returned in named data fields, capped in size; an oversize result is cut with a `truncated` flag. |
| REQ-MCP-006 | There are no tools for API key management. The only delete tools are removing a manual dependency, deleting a train milestone and removing a service version from a train. |
| REQ-MCP-007 | A `user` can delete a milestone using `delete_milestone`, with the same result and tenant isolation as REST. The tool is marked destructive and is not visible or callable by a `viewer`. |
| REQ-MCP-008 | A `user` can remove a service version from a train using `remove_train_member`, with the same result and tenant isolation as REST. The tool is marked destructive and is not visible or callable by a `viewer`. |
