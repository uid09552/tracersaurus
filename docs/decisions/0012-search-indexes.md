# ADR 0012: Search with pg_trgm and tsvector

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (k), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

Users search projects by name substring and label (T2.2), packages by purl, name, type, version and tag (T8.1), and later release notes by text. Data is small per tenant (about 2,000 services, tens of thousands of packages).

## Options

**A. Postgres only: `pg_trgm` GIN indexes for substring and similarity, `tsvector` GIN for full text, B-tree for exact matches, GIN on label arrays and tag `jsonb`.**
* No extra system; row-level security applies; consistent with writes.
* `pg_trgm` is a contrib extension that must be allowed by the managed Postgres.

**B. A search engine** (OpenSearch, Meilisearch, Tantivy embedded).
* Better ranking and fuzziness. A second store to sync and isolate per tenant.

**C. `ILIKE` without indexes.** Fine at today's size, degrades without warning.

## Recommendation

**A.**

* Indexes lead with `tenant_id` where the index type allows it (B-tree, and GIN through `btree_gin` for `tenant_id` plus trigram), so the tenant filter is applied first.
* Name search: `name ILIKE '%' || $q || '%'` backed by a trigram GIN index; minimum 2 characters; user input escaped for `%` and `_`.
* Exact name and purl: B-tree (`text_pattern_ops` or the package-key hash from the glossary).
* Labels: `text[]` with a GIN index; tags: `jsonb` with `jsonb_path_ops`.
* Release notes (when needed): a generated `tsvector` column with the `simple` configuration, so no language is assumed.
* Migrations create `pg_trgm` and `btree_gin` (T1.3); the Helm docs state that the managed Postgres must allow them.

**Trigger for reconsidering.** If search p95 exceeds 300 ms at 10 times the stated scale (T9.1), or users need ranked fuzzy search across entities, write an ADR comparing B. A graph extension is covered by ADR 0004.

## Decision

Pending approval.

## Consequences

* **Security.** A05: parameterized queries, wildcards escaped. A06: minimum query length and page size limits.
* **Operations.** Two contrib extensions to allow.
* **Rollout.** T1.3 (extensions), T2.2, T8.1.
