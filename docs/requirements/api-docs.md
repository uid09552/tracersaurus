# Requirements: API documentation (DOC)

* **Status:** Proposed.

| ID | Requirement |
| --- | --- |
| REQ-DOC-001 | `/swagger` serves Swagger UI for the API contract `api/openapi.yaml`, which is served as `/swagger/openapi.yaml`. The UI loads its files and the contract from the same server only. |
| REQ-DOC-002 | Through the gateway, `/swagger` needs a browser login like the pages of the UI. |
