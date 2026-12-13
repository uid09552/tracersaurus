# Tenants: provisioning

Tenants are created by an operator with the CLI, never through the API
([ADR 0015](../decisions/0015-tenant-provisioning.md)). The command connects
with `database_url` (the application role) and needs no other setting.

```sh
tracersaurus tenant create acme --display-name "Acme Inc"   # prints the id
tracersaurus tenant list                                     # name, id, created (tab-separated)
```

* **stdout** carries only the result (the id, or the list). Logs and the audit
  event go to **stderr**, so `ID=$(tracersaurus tenant create acme)` works in a
  script or Job. There are no prompts.
* **Exit codes:** `0` done; `1` refused or failed (`tenant already exists`, a
  bad name, no `database_url`, database down). A refusal changes nothing.
* **Names:** 3 to 63 characters, lowercase letters, digits and `-`, starting
  with a letter, not ending with `-`. The token's tenant claim must equal the
  name exactly. `demo` is for dev mode; `admin`, `system`, `default` and
  `public` are kept back.
* **Display name:** optional, 1 to 200 characters, no control characters.
* **Audit:** every attempt writes an `audit` event (`write`, resource `tenant`,
  the operator from `USER`, `LOGNAME` or `KUBERNETES_SERVICE_ACCOUNT`), and a
  success also logs `tenant.created` with name, id and operator.
* There is no delete command.

Layers: `domain::TenantName` validates; `application::tenants::Tenants` is the
use case and audits; `infrastructure::PgTenantRepository` writes `tenants`
(unique violation means "already exists"); `apps/service/src/tenants.rs` is the
CLI adapter. Ids and times are formatted by Postgres (`id::text`, `to_char`),
so the service needs no `uuid` or time crate.
