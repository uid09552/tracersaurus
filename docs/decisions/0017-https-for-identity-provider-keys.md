# ADR 0017: HTTPS for the identity provider's key set

* Status: Accepted
* Date: 2026-12-14
* Approver: uid09552 (option A, license exception for `ring`)
* Task: T1.5, [#21](https://github.com/uid09552/tracersaurus/issues/21)

## Context

The service must fetch the identity provider's signing keys (JWKS and the OIDC discovery document) **over HTTPS** ([auth design](../designs/auth-rbac-mcp.md) section 4, REQ-AUTH-008). Almost every real identity provider is HTTPS-only. The T1.5 change ships token verification with a key fetcher that only speaks plain HTTP to loopback (enough for a local Keycloak), and refuses every other address at startup rather than downgrading. A TLS client needs a TLS library and a crypto provider: a new trust boundary and several new crates, so it needs this decision first. The dependency policy allows MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 and CC0.

## Options

**A. `rustls` with the `ring` crypto provider, and `webpki-roots` (or the platform store).** Pure Rust TLS plus `ring`. `ring` is licensed under ISC with parts under the OpenSSL/BoringSSL terms, which `cargo deny` does not accept without a recorded exception; `webpki-roots` is MPL-2.0 / CDLA, which is also not on the allow list. Needs two license exceptions with a named approver.

**B. `rustls` with `aws-lc-rs`.** Maintained by AWS, FIPS option. Its license expression includes `OpenSSL`, not allowed; it also needs a C toolchain (CMake) in the image build.

**C. `rustls` with the RustCrypto provider (`rustls-rustcrypto`).** All MIT/Apache. Less mature and not audited like `ring`; fewer eyes on a security boundary.

**D. Do not terminate TLS in the service.** The gateway ([ADR 0013](0013-gateway.md)) validates tokens, or a sidecar serves the key set on loopback. Removes the dependency, but moves the authentication trust boundary out of the service, which contradicts the approved auth design (the service validates every request, including MCP).

**E. Operator-run key sync.** A job writes the key set to a file the service reads. No TLS in the service, but keys rotate by operator action; slower revocation, more moving parts.

## Recommendation

**A**, with the two license exceptions recorded in `backend/deny.toml` (crate, version, license, reason, approver), the platform trust store through `rustls-native-certs` (Apache-2.0/MIT/ISC) instead of `webpki-roots` so that the MPL data set is not needed, and `ring` only for TLS. 

## Decision

**Option A** (accepted by uid09552 in the T1.5 session): `rustls` 0.23 with the `ring` provider and `tokio-rustls` for the connection, the platform trust store through `rustls-native-certs`. No `webpki-roots`. The provider is passed explicitly, so no process-wide default is installed.

**Pin:** `rustls` is pinned to `=0.23.47`. From 0.23.48 every route to the `ring` provider (`ring::default_provider`, `ClientConfig::builder`) is `deprecated` ("no post-quantum algorithms"); the build treats warnings as errors and lint suppressions are not allowed, so the pin keeps the build clean. `cargo deny` checks advisories on the pinned version. Revisit when rustls offers a non-deprecated `ring` path or when switching to option B. The pin needs an explicit bump decision, it will not follow patch releases.

License exception for `ring` 0.17: recorded in `backend/deny.toml`. Its declared expression (`Apache-2.0 AND ISC`) uses allowed licenses, so `cargo deny` needs no technical exception, but the crate ships code derived from BoringSSL/OpenSSL, so the approver accepted it explicitly.

## Consequences (security, operations, migration and rollout)

* **Security:** certificates are verified against the platform store; there is no flag to skip verification. The fetch keeps its 5 second timeout, 1 MiB limit and one-per-minute refresh limit.
* **Operations:** the image needs CA certificates (a distroless image has them in the `static` or `base` variants). Air-gapped installs can set `jwks_url` to an internal HTTPS address.
* **Rollout:** nothing changes for loopback HTTP. Existing configuration keeps working; the HTTPS error message at startup is gone; an https address needs CA certificates on the system or the service does not start.
