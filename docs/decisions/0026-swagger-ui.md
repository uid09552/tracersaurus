# ADR 0026: Swagger UI for the API contract, served by the backend

* Status: Proposed (accepted by merging the pull request that adds it)

## Context

Pipeline authors need to browse and try the API. The contract is `api/openapi.yaml`.

## Options

1. `utoipa-swagger-ui` with embedded files, serving the contract file.
2. Vendor `swagger-ui-dist` into the repository and serve it with own code.
3. Serve it from the UI container (a frontend dependency).

## Decision

Option 1. The crate `utoipa-swagger-ui` (features `axum`, `vendored`) embeds the UI,
so a build downloads nothing and the running service loads nothing from elsewhere.
It serves `api/openapi.yaml` as it is, not the document generated from the code.

* Dependency: MIT OR Apache-2.0, maintained with `utoipa`, which we already use;
  it adds a zip reader for the embedded files. `cargo audit` and `cargo deny` cover it.
* `/swagger` holds no tenant data and the backend asks for no credentials there.
  The gateway asks for a browser login, as for the pages of the UI.
* The route sends its own Content-Security-Policy (scripts from this server only);
  the gateway does not overwrite it with the API's `default-src 'none'`.
* The backend image needs the build context `api` (as the UI image already does).

## Consequences

Every signed-in user of any tenant can read the contract. It names no customer
data. "Try it out" calls the API as the caller: with an API key entered under
"Authorize", or with the browser session for reads.
