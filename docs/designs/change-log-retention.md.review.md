# Review of change-log-retention.md

Two fresh-context reviewers (design and security; implementability and code
claims), 2026-12-25, not the full set of eight. Nothing was run. This is
evidence, not approval. The revised design below was not reviewed again.

| Rank | Finding | Answer in the design |
| --- | --- | --- |
| Blocker | A `DELETE` policy alone with `FOR UPDATE SKIP LOCKED` removes nothing under a non-superuser owner; superuser tests would not notice | Delete tenant by tenant under `tenant_isolation`; test with an ordinary owner |
| Blocker | The caller chose the period, so the application could erase history with retention off | Period held by the owner in `retention_settings` |
| Major | `NULL` arguments bypass the limits | `STRICT` |
| Major | The permanent-deletion record would expire (REQ-AUD-006) | Kept |
| Major | New index would block writes while building | No new index |
| Major | Helm `config` block does not exist | `extraEnv` |
| Major | Worker loop underspecified | Own task, retry, shutdown, metrics |
| Major | Tests, guides and configuration details missing | Listed |
