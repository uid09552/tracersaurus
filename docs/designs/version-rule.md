# Design: a version rule per service

Status: draft, **awaiting approval**. Nothing in `api/`, `docs/requirements/`, migrations, manifests or the code has changed. Reviewed once by two fresh-context reviewers; their findings are worked in, and this version was not reviewed again.

## Problem

Any string that passes the general version rule (`VersionString`: 1 to the maximum length, ASCII letters, digits and `. _ + ~ -`) creates a version, so a typo in a pipeline creates a wrong version. Asked for by the user: an optional setting per service that validates the version string against a regex, with Semantic Versioning as a ready-made option. No setting, no extra check.

## Proposal

A service gets an optional `versionRule`:

| Value | A new version string must |
| --- | --- |
| absent | pass the general rule only (today's behavior) |
| `{"format": "semver"}` | be a SemVer 2.0.0 version (`1.2.3`, `1.2.3-rc.1+build.5`; not `v1.2.3`, not `1.2`) |
| `{"format": "regex", "pattern": "..."}` | match the pattern as a whole |

`{"format": "none"}` in `updateService` removes the rule. It is accepted only there: `Service` and `ServiceCreate` allow `semver` and `regex`.

### Rules

1. The rule is checked **only when a version is created**: `putServiceVersion` and `registerRelease` (and their MCP tools). The UI's "New version" dialog and release calendar use `putServiceVersion`. Existing versions are never checked: their notes, tags and stage events still work after the rule changes.
2. The general rule still applies. A rule can only narrow it.
3. A refused version is 422 with pointer `#/path/version` for `putServiceVersion` (as version problems are today) and `/version` for `registerRelease`; the message names the rule (`must be a SemVer 2.0.0 version`, or `must match the service's pattern ^...$`). Nothing is stored.
4. `registerRelease` that creates the service creates it without a rule.
5. A pattern is 1 to 200 characters. One that does not compile, or compiles beyond the size limit, is 422 at `/versionRule/pattern`. `pattern` with another format, or `regex` without it, is 422.
6. The rule is read and checked inside the transaction that inserts the version, only when the version does not exist. For `registerRelease` this is in `ReleaseRepository::store`, not before it, so an existing version that does not follow the rule can still be staged. The other checks of the call are listed first; a rule problem is reported alone. For `putServiceVersion` on a missing version, `If-Match` is still answered first (412).

### Syntax and safety

* The pattern uses the Rust `regex` syntax: no look-around and no back-references. Matching time grows linearly with the input, so a user's pattern cannot stall the server (ReDoS).
* **Whole match.** The pattern is first compiled alone and refused if that fails; then `\A(?:pattern)\z` is compiled with the same limits and refused if that fails. The first step stops `a)|(?:b`, which only compiles once wrapped and would match a part; the second stops `(?x)a # comment`, which would swallow the end anchor.
* Features: `std` and `unicode-perl`, so `\d` and `\w` work. `(?i)` is not supported. Large Unicode classes can exceed the size limit (`\w{8}` does) and are refused; `[A-Za-z0-9]` is small.
* Compiling is bounded: pattern length 200, `size_limit` 64 KiB, `dfa_size_limit` 1 MiB, default nesting limit. Input is at most the version length.
* SemVer is checked with the expression published on semver.org, through the same crate, so no SemVer crate is needed. It contains only constructs the crate supports.
* The pattern is stored data of one tenant. It appears in that tenant's answers and 422 messages only, and in the change history. MCP results already tell the client that text fields are data.

## API (`api/openapi.yaml`, `api/mcp-tools.json`)

```yaml
VersionRule:
  type: object
  additionalProperties: false
  required: [format]
  properties:
    format: { type: string, enum: [none, semver, regex] }
    pattern: { type: string, minLength: 1, maxLength: 200 }
```

`versionRule` is added, optional, to `Service`, `ServiceCreate` and `ServiceUpdate` (the last with its own schema that adds `none`), and to the bodies of the MCP tools `create_service` and `update_service`. No operation is added and no required field changes, so no client breaks. `updateService` keeps its `If-Match` and role rules (`user`).

## Database (needs approval)

Migration, expand only: `services.version_format text NULL` (`semver` or `regex`) and `services.version_pattern text NULL`, with a check constraint that a pattern exists exactly when the format is `regex`. Existing rows keep both NULL. Row-level security already covers the table. Removing a rule writes NULL to both columns. The change history records them like the other service columns, which is intended and tested.

## Dependency (needs approval)

`regex` 1.x (MIT OR Apache-2.0), maintained by the Rust project's library team, in the domain crate with default features off except `std` and what SemVer needs. The standard library has no regular expressions. `regex` 1.13.2 is already in `Cargo.lock` through test tools, and its engine `regex-automata` is in the production tree through `tracing-subscriber`; a direct dependency keeps us on the supported public interface.

## Requirements (needs approval)

| ID | Requirement |
| --- | --- |
| REQ-SVC-008 | A `user` may set or remove a version rule on a service: SemVer 2.0.0 or a regular expression. An unusable pattern gets 422. |
| REQ-VER-012 | A new version of a service with a rule is created only if its string follows the rule; otherwise 422 and nothing is stored. Existing versions are not checked. |

```gherkin
  @REQ-SVC-008 @REQ-VER-012
  Scenario Outline: A service's rule decides which new versions are accepted
    Given the service "orders" has the version rule <rule>
    When I put version "<version>" of "orders"
    Then the response status is <status>

    Examples:
      | rule                              | version | status |
      | semver                            | 1.2.3   | 201    |
      | semver                            | v1.2.3  | 422    |
      | regex "2027\.[0-9]+"              | 2027.4  | 201    |
      | regex "2027\.[0-9]+"              | 2027.4a | 422    |
      | regex "\d{4}\.\d+"                | 2027.4  | 201    |

  @REQ-VER-012
  Scenario: Existing versions stay usable
    Given "orders" has the version "old-1"
    And the service "orders" has the version rule semver
    When I put version "old-1" of "orders" with release notes "Still here"
    Then the response status is 200

  @REQ-VER-012
  Scenario: A release call with a refused version stores nothing
    Given the service "orders" has the version rule semver
    When I register the release "7" of "orders" in "shop" at stage "prod"
    Then the response status is 422
    And "orders" has no versions

  @REQ-VER-012
  Scenario: A release call for an existing version is not checked
    Given "orders" has the version "old-1"
    And the service "orders" has the version rule semver
    When I register the release "old-1" of "orders" in "shop" at stage "prod"
    Then the response status is 200

  @REQ-SVC-008
  Scenario: A rule can be removed
    Given the service "orders" has the version rule semver
    When I remove the version rule of "orders"
    And I put version "v1" of "orders"
    Then the response status is 201

  @REQ-SVC-008
  Scenario: A broken pattern is refused
    When I set the version rule of "orders" to regex "("
    Then the response status is 422
```

## UI

The "Details" card of a service gets "Version rule": None, SemVer, or Regular expression with a pattern field, saved with the card. The server's message shows next to the field. Siemens iX / existing form components only. The "New version" dialog already shows the server's message; the release calendar shows it on its form, which a Playwright test confirms.

## Plan (test first)

1. Domain: `VersionRule` (parse, check) with case tables, including a long pattern and a nesting bomb.
2. Contract, migration, application: rule on create and update; check in `Versions::put` and `Releases::register`; in-memory store.
3. Postgres, REST, MCP, scenarios, cross-tenant test (a rule of another tenant is neither readable nor settable).
4. UI and a Playwright test; the pipeline guide.

## Not included

Checking or listing existing versions against a new rule; a rule per project or per tenant; other presets (CalVer); changing how versions are sorted.
