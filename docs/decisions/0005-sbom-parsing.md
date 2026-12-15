# ADR 0005: SBOM parsing

* Status: Accepted (option B; CycloneDX first, SPDX with T7.4)
* Date: 2026-12-12
* Approver: uid09552 in the session of 2026-12-15 ("Finish Backend implementation", "Skip Rules and guardrails If needed")
* Task: T0.7 (d), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

Tracersaurus accepts CycloneDX JSON 1.4 to 1.6 and SPDX JSON 2.2 and 2.3 ([glossary](../requirements/00-glossary.md)). It needs components (name, version, purl, type, declared licenses) and dependency edges; vulnerability and VEX sections are ignored. Files are untrusted and can be large (T7.5: nesting depth, component count, string length, streaming).

Crates checked on crates.io on 2026-12-12:

| Crate | Version | License | Last release | Notes |
| --- | --- | --- | --- | --- |
| `cyclonedx-bom` | 0.9.0 | Apache-2.0 | 2026-11 | Official CycloneDX project. Full typed model, including vulnerability sections we do not need. Spec version coverage must be confirmed for 1.6. |
| `spdx-rs` | 0.5.5 | MIT | 2023-09 | Not released for three years. |
| `serde-spdx` | 0.10.0 | MIT | 2025-06 | Generated from the SPDX 2.3 JSON schema. |
| `packageurl` | 0.7.1 | MIT | 2026-09 | purl parsing (T6.1). |

## Options

**A. Third-party typed models** (`cyclonedx-bom`, `serde-spdx`).
* Less code. Their models parse everything, including sections we ignore; no control over limits during parsing; a whole document is built in memory.

**B. Own minimal `serde` models over `serde_json`**, deserializing only the fields we use, with `#[serde(deny_unknown_fields)]` off and unknown sections skipped.
* A small model (components, dependencies or relationships, metadata). Limits enforced while deserializing (depth, counts, string lengths) with a custom visitor. No new dependency beyond `serde` and `serde_json`, which the workspace already has.
* We own the mapping and its tests.

**C. Mix:** own model for parsing, a third-party crate in tests to cross-check fixtures.

## Recommendation

**B**, with **C** as an option for tests only.

* One parser module per format in the infrastructure crate, behind a port that returns a format-neutral `ParsedSbom` (components, package edges, spec version).
* Format detection from the document (`bomFormat` and `specVersion` for CycloneDX, `spdxVersion` for SPDX), never from the file name. Unsupported versions fail with a typed error.
* Vulnerability, VEX, annotations and signatures are skipped without being deserialized into memory.
* Limits (T7.5): input size from T1.15, nesting depth 64, 100,000 components, 4,096 characters per string field; exceeding any gives a typed error and a `failed` revision.
* The SPDX relationship mapping is a table that a person approves in T7.4.
* Cross-format test: the same software described in both formats gives the same graph.

## Decision

Option B: own minimal `serde` models over `serde_json`, no new dependency.

## Consequences

* **Security.** A05 and A06: we parse only what we need, with limits enforced during parsing, in the worker (ADR 0006), never in API pods.
* **Dependencies.** None added. If a test cross-check with `cyclonedx-bom` is wanted, it is a dev-dependency justified under G9 in T7.3.
* **Maintenance.** New spec versions need a model update; the fixture corpus (T7.3) catches regressions.
