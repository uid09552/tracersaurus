# Stage bars from release train milestones

Status: requirements and scenarios approved in the session.

## Problem and scope

The release train panel draws stage spans from its member service versions'
stage dates. Some trains instead have dates only in milestones named for a
stage, such as `PROD week start` and `PROD week end`. Those milestones appear
as bubbles but do not produce a stage bar.

Show milestone-derived stage ranges in the existing train panel. This is a
display interpretation of milestone names, not a Release, a Stage assignment,
a recorded stage event, or a workflow transition. Do not change the service
version timeline, the calendar, train milestones, stored data, or REST/MCP
semantics. No new dependencies, tables, migrations, or use cases.

## Rules

* Use the current active stages of the selected project, in their configured
  order. Match their literal names case-insensitively against each milestone
  name. A match must be bounded by the start/end of the name or by a character
  other than a Unicode letter, combining mark, number, or underscore. Match
  the entire configured stage name, including any spaces or punctuation.
  Treat names as text, not regular expressions.
* One milestone can match multiple stages: `ALPHA/PROD` matches both. `PROD`
  does not match `PRODUCTION` or `PROD_2`. Lowercase using JavaScript's
  locale-independent `toLowerCase`, without Unicode normalization; do not infer
  unconfigured or archived stages. A renamed stage is matched using its current
  name, so earlier names no longer match.
* For each train and stage with matching milestones, the inclusive bar goes
  from the earliest to the latest matching `plannedDate`; a single milestone
  yields a one-day bar. Include all milestones of that train, including dates
  outside the shown range and outside the train's dates. Clip only for drawing
  the selected range. A milestone's reached state and actual time do not
  replace its planned date.
* Milestone-derived dates take precedence per stage. For a stage without
  matching milestones, retain the existing member-derived stage span,
  calculated before replacing any spans. If neither source yields a span,
  retain the existing plain train bar. If spans exist but none intersects the
  viewport, show the plain train bar when it intersects the viewport.
* Place spans in configured stage order in the first available non-overlapping
  lane; inclusive endpoints on the same day overlap. Row height grows with
  the number of lanes, below the existing milestone bubble lanes. Do not hide
  lanes or use a fixed-height clipped row. Keep horizontal scrolling on narrow
  screens.
* Give each bar an accessible name with stage, full inclusive dates in
  `DD-MM-YYYY` and source (`milestones` or `member stage dates`), even when
  its drawn portion is clipped. Add an equivalent train-stage text table;
  the existing member service-version date table is not that alternative.
  Do not present this interpretation as a recorded stage event or proof of
  deployment. Keep the existing milestone bubbles. A bar is styled done
  only when its end date is before today, as today.

## Data flow and failure

The dashboard loads the active project stages with `includeArchived=false`
through the existing `GET /projects/{projectId}/stages`. The existing timeline
response provides member stage windows and the bubbles. Its milestone list
may be range-limited, so do not use it to calculate stage bars. Instead load
the complete existing `GET /trains/{trainId}/milestones` list for each visible
train. Neither endpoint changes; no OpenAPI diff.

Track loading, successful and failed states independently for stages, timeline
and each train's milestone list. Only a successful empty milestone list permits
ordinary member-date fallback. While stages or a train's milestones are loading
or have failed, show available member-derived bars explicitly as member dates,
mark that train's milestone stage interpretation unavailable, and do not claim
there are no matching milestones. When the timeline fails, retain available
milestone-derived bars but mark member dates and bubbles unavailable. A failed
refresh may keep previously loaded data for the same project and train only if
it is marked stale. Show an iX partial-data notice, the trace ID when supplied,
and retry for the affected read. Do not display another project's old data.
If timeline reports `truncated`, keep returned rows, warn that data is omitted,
and ask the user to narrow the range. Do not treat omitted windows as empty.

Key milestone state by project and train, deduplicate train IDs, and bound
in-flight calls to six. Cache while a train remains visible; a range-only change
does not refetch its full milestone list. Evict removed trains, cancel
abandoned requests, and refresh on navigation and window focus. Add abort
support to the existing API wrapper. Guard application of responses by
project and request generation, and timeline responses additionally by range,
so late results cannot overwrite current data. Continue using existing
authenticated, tenant-scoped REST operations; never persist the association.

## Proposed requirements and scenarios

These change the train panel's current REQ-DSH-037. Existing REQ-TRN-011 continues to describe API stage
windows from member service versions.

* **REQ-DSH-043 — milestone range and precedence**
  Given project stages `INTEG`, `ALPHA`, `PROD` and train `RT41` has milestones
  `PROD week start` on 2027-01-11 and `PROD week end` on 2027-01-17,
  and member-derived PROD dates are different,
  when the train panel includes those dates,
  then its PROD bar runs from 11-01-2027 through 17-01-2027 and says it is
  derived from milestones. Earlier and later milestones both contribute,
  including when outside the selected panel range.
* **REQ-DSH-044 — matching and fallback**
  Given milestone `alpha/PROD checkpoint` on 2027-01-12,
  when the panel draws the train,
  then ALPHA and PROD each have a one-day bar on 12-01-2027.
  Given `PRODUCTION` and `PROD_2` with no other matches,
  then neither is a PROD milestone. A stage without a matching milestone
  retains its existing member-derived span; a train without either source
  retains the plain bar.
* **REQ-DSH-045 — visible overlaps and failures**
  Given two stage bars overlap, when shown on the train panel, then both bars
  and their stage names are visible and their full dates and source are in
  accessible text and the train-stage table.
  Given the milestone read for one train fails, when the panel is shown,
  then that train's member-date bars remain labeled as such, its
  milestone-derived stage information is marked unavailable with any trace ID,
  retry is offered, and successful trains remain unchanged.
  Given a timeline response is truncated, when the panel is shown, then a
  warning identifies omitted data and suggests narrowing the range.
  Given a project switch while requests are in flight, when old requests
  complete, then none of their results appear in the new project.

## Implementation and tests

Add the approved requirements and executable BDD
scenarios before implementation, updating REQ-DSH-037 and REQ-DSH-040 for the
new precedence, data sources and failure behavior. First write failing focused unit tests for
literal Unicode-boundary matching, multiple stages, first/last dates outside
the viewport, single milestones, per-stage precedence, fallback, and
overlapping layout. Test underscore, combining marks, emoji, different
capitalization and composed versus decomposed names. Add component tests for
per-train stage labels, each source's loading/error/retry, timeline truncation,
project and range switches, duplicate IDs and stale asynchronous responses.
Verify existing cross-tenant negative tests for stages, timeline and milestones.
Add Playwright scenarios driven by the approved requirement IDs. Then implement
the smallest frontend change using existing API clients, tokens, and stage
styling. Check narrow layouts and keyboard/screen-reader text.

## Security and alternatives

A01/A07: existing server-side tenant and role checks remain authoritative; no
client-supplied tenant ID. A05: stage and milestone names are untrusted; use
literal matching and Angular text interpolation, never HTML or dynamic regular
expressions. A06: stage count is capped at 20 and concurrency at six. The existing milestone
list API is unpaginated and has no documented item bound: process each result
in one pass without creating per-stage copies, but its response size remains
an existing resource risk. A server-side limit or pagination would need a
separately approved API change; silently truncating would yield incorrect
first/last dates. A10: distinguish failed from empty reads and allow retry.
A02/A03/A08/A09: no configuration, dependency, stored release fact, or new
logging. Verify existing API cross-tenant coverage remains unchanged.

Alternatives: interpreting only milestone prefixes misses the supplied
`ALPHA/PROD` example; parsing arbitrary names as regex is unsafe and
unpredictable. Adding an explicit milestone-stage field is more reliable but
requires an API and schema change and does not address existing names without
migration. Changing server stage windows would conflate inferred milestone
ranges with member stage status and alter the API.
