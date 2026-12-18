# Goldfish review: navigation consolidation

* **Date:** 2026-12-18
* **Reviewer:** fresh-context design review
* **Document:** [navigation-consolidation.md](navigation-consolidation.md)

## Findings and resolutions

### Blocker: human approval is outstanding

The proposal changes user-visible navigation and the requirement scenarios need
person approval before implementation. This is an approval gate, not something
the draft can resolve itself. The design remains unapproved; do not change
protected requirements or UI design files until approval.

### Major: canonical UI guide disagrees with the implementation

The menu documented in `DESIGN.md` differs from the current six-item menu and
the proposed four-root structure. The design now shows the exact proposed
replacement wording. No protected UI design file was edited.

### Major: active-route and category behavior needed precision

The design now lists the route prefixes and describes native Siemens iX category
active/expanded behavior, including the expanded and collapsed menu cases.

### Major: accessibility verification needed acceptance criteria

The design now specifies keyboard category activation, focus movement and
restoration on Escape, active deep-route context, and axe checks at desktop and
compact widths.

### Nit: security applicability was implicit

The design now names OWASP A01 and A02 and states that routes remain protected by
server-side role and tenant checks.

## Review status

The identified design gaps have been addressed. The approval gate was satisfied
by uid09552 on 2026-12-18. This review is evidence for that decision, not
approval.
