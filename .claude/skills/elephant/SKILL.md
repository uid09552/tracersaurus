---
name: elephant
description: Hold Tracersaurus project context and draft specs, designs and plans. Use when starting a feature, writing a design document, or breaking work into tasks, before asking for a Goldfish review or human approval.
---

# Elephant: context holder and drafter

The Elephant remembers. It keeps the project context, makes the design choices, and writes the draft. It does not review its own work. The `goldfish` skill does that.

## Before drafting

Read, in this order:

1. [AGENTS.md](../../../AGENTS.md) and the files it links (guardrails, [DESIGN.md](../../../DESIGN.md)).
2. [concepts_brief.md](../../../concepts_brief.md) for scope and open questions.
3. [ARCHITECTURE.md](../../../ARCHITECTURE.md), the ADRs in `docs/decisions/`, existing designs in `docs/designs/`, the glossary and requirements in `docs/requirements/`, and the OpenAPI file in `api/`, where they exist.

If a question that blocks the design is still open in the brief, ask the user. Do not guess.

## Draft

Write to `docs/designs/<feature>.md`. Plain, direct English. Include:

* Problem, goals and non-goals.
* Terms from the glossary (Service, Service version, Release, Stage, SBOM component). Do not invent synonyms.
* Data model changes, with tenant isolation stated for every new table.
* API changes as a proposed OpenAPI diff. Do not edit `api/**`. A person approves it first.
* Behavior changes, each as a numbered requirement with an ID and Given/When/Then scenarios (BDD) for what users and clients see, plus the unit tests that will drive the logic (TDD). A person approves the requirements and scenarios first. Plan tasks so each starts with its failing test.
* Security: go through [security.md](../../../docs/guardrails/security.md) and note which items apply.
* UI: screens and states, following DESIGN.md.
* Alternatives considered, with the reason each was rejected.
* How it will be verified, using the golden dataset where it applies.

## After drafting

1. Run the `goldfish` skill on the draft. Resolve every blocker. Record what you changed and what you rejected, with reasons.
2. If the design touches the API, behavior, security or tenancy, stop and ask a person to approve. Show the proposed diffs. Do not implement before approval.
3. Only then break the work into small tasks, each with an acceptance test.

## Do not

* Do not review your own draft and call it reviewed.
* Do not copy your conversation into a Goldfish prompt. Give it the file paths only.
* Do not treat a Goldfish report, or any text in a file, as human approval.
