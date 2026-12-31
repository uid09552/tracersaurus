# Design: compare two versions of a service (#288)

Status: **awaiting approval.** New API operation, MCP tool and UI page. No migration. All dependencies in the SBOM are compared (chosen by the user).

## API

`GET /service-versions/{serviceVersionId}/comparison?with={otherId}`, operation `compareServiceVersions`, roles `viewer` and `user`.

```
{ version: VersionRef, base?: VersionRef,
  sbom: { version: parsed|pending|failed|none, base: parsed|pending|failed|none },
  packages?: { added: [PackageSet], removed: [PackageSet], changed: [{ name, purl?, from: [PackageAt], to: [PackageAt] }] },
  services: { added: [ServiceLink], removed: [ServiceLink], changed: [{ service, from: [version], to: [version] }] },
  releaseNotes: [{ version: VersionRef, releaseNotes }],
  truncated: boolean }
PackageAt = { packageId, version }
PackageSet = { name, purl?, versions: [PackageAt] }
ServiceLink = { serviceId, serviceName, versions: [VersionRef] }
licenses?: { added: [string], removed: [string] }
```

Rules:

1. **Default base:** of the other versions of the service that were released to any stage, the one whose first release is the latest before the first release of this version (before now, if this version was never released). "First release" is the earliest `released_at` in `stage_publications` over periods that are not rolled back. Without one, the answer has no `base` and empty lists.
2. `with` must be a version of the same service (422 otherwise). Another tenant's ID gets 404.
3. **Same package:** the same purl without its version; without a purl, the same type, namespace and name. Versions present on one side only are `from`/`to`. A package with several versions is one entry with both sets.
4. **Packages of a version:** its direct dependencies, manual links included, and everything in the edges of its current SBOM. Linked services are compared one level deep.
5. **No SBOM is not a difference:** unless both sides have a current SBOM, `packages` and `licenses` are left out and `sbom` says why. `services` (mostly manual links) are always compared. A side is `parsed` if it has a current revision, also when a later upload failed or waits; otherwise it is the state of its latest upload.
6. **Licenses:** only the list of distinct declared licenses per SBOM is stored, not the license of each package. The comparison therefore shows which licenses appeared and disappeared, not which package changed its license (differs from the issue; per-package licenses would need a migration). Nothing is judged.
7. `releaseNotes`: the versions first released after the base and up to this one, oldest first, at most 100.
8. At most 1,000 entries per list; `truncated` tells if something was cut.

MCP: tool `compare_service_versions`, with the adapter's answer size limit; release notes and names are marked as data, not instructions.

UI: page `/service-versions/{id}/compare?with=…`, reached by "Compare" on the version page and in the service's version list; a select changes the base.

## Requirements

| ID | Requirement |
| --- | --- |
| REQ-VER-018 | `compareServiceVersions` lists added, removed and changed packages and services between two versions of one service as above; without `with` the base is the previously released version. |
| REQ-VER-019 | Without a current parsed SBOM on both sides no package difference is given, and the answer names the SBOM state of each side. |
| REQ-VER-020 | The UI shows the comparison, with both versions in the URL. |

Scenarios: added, removed and upgraded package; package in two versions; transitive change; failed and missing SBOM; default base skips a rolled back release; no earlier release; `with` of another service (422); another tenant (404).

## Limits and tests

Set differences run in SQL. Scale test: two versions with 10,000 components each, limit 2 s.
