# Design: release report of a release train (#290)

Status: **awaiting approval.** New API operation, MCP tool and UI buttons. No migration. JSON and Markdown (chosen by the user).

## API

`GET /trains/{trainId}/report?format=json|markdown` (default `json`), operation `getTrainReport`, roles `viewer` and `user`.

Content: `generatedAt` and `generatedBy` (display name); the train (project, name, description, dates); milestones; per member the service, version, release notes, the planned dates, releases and rollbacks per stage (by the events as corrected today), and the current SBOM as `{ format, specVersion, sizeBytes, sha256 }`, or `null`.

* At most 500 members; a larger train gets 422 (`report-too-large`) instead of an incomplete record.
* `markdown` is `text/markdown; charset=utf-8` with `Content-Disposition: attachment` and a file name built from the train ID, never from user text. JSON has the same content.
* **Injection:** every string a person or pipeline entered is treated the same way: one-line values (train, milestone, stage, service and person names, version strings, sources) are flattened to one line with Markdown and HTML characters escaped; free text (train description, release notes, rollback reasons) is in a code fence longer than any run of backticks in it. Each kind is tested. There is no CSV or spreadsheet output.
* The report is not signed. It records what Tracersaurus held at `generatedAt`; it does not prove compliance.

MCP: tool `get_release_report` (JSON). It uses the adapter's answer size limit (too large is an error) and marks entered text as data, not instructions. UI: "Download report" (JSON, Markdown) on the train page.

## Requirements

| ID | Requirement |
| --- | --- |
| REQ-TRN-018 | `getTrainReport` returns the content above in JSON or Markdown; checksums are those of `downloadSbom`; a member without an SBOM says so. |
| REQ-TRN-019 | Text entered by users cannot add markup to the Markdown report; a train with more than 500 members gets 422. |
| REQ-TRN-020 | The train page downloads the report in both formats. |

Scenarios: full report; rollback listed; no SBOM; hostile names and notes; too large; another tenant (404).
