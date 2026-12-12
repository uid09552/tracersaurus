---
name: take-task
description: Pick an open task from GitHub issues and tasks.md, claim it by assigning the issue, implement it test-first, tick the checkboxes, and open a pull request linked to the issue. Use when the user wants to start working on the next task or on a specific issue.
---

# Take task: claim, implement, hand over as a PR

Invoking this skill is the user's request to create a branch, commit, push and open a PR for the one task chosen below. It authorizes nothing else. Never merge the PR.

## 1. Ask the user (before touching anything)

Use AskUserQuestion, in one call:

1. **Who are you?** The GitHub login that becomes the assignee of the issue and the PR. There is no default. Offer the login from `gh api user --jq .login` as an option, plus "Other".
2. **Which task?** Options: "Next meaningful task" or "A specific issue" (then ask for the number or task ID, such as `#14` or `T1.2`).

## 2. Choose the task

Read [tasks.md](../../../tasks.md) and list open issues: `gh issue list --state open --limit 100 --json number,title,assignees,labels`.

* Skip issues that already have an assignee, and tasks marked `[~]` or `[x]`.
* **Next meaningful:** the first `[ ]` task, in phase order, whose `Needs` are all `[x]` and whose issue is unassigned. Prefer one that needs no approval. If every candidate needs approval, pick the first and say so in step 4.
* **Specific:** use the one named. If it is assigned to someone else, has unmet `Needs`, or is `[x]`, stop and tell the user. Do not take it over.
* Tell the user which task you picked and why, in two lines.

## 3. Claim it (first write action)

1. `gh issue edit <n> --add-assignee <login>`.
2. In `tasks.md`, change the row from `[ ]` to `[~]`. This is a status edit, not a behavior change.
3. Comment on the issue: "Started by @<login> with Claude Code." Put the login in backticks if it is not a real person to notify.
4. Create the branch from an up-to-date `main`: `git switch -c <type>/<n>-<short-slug>`.

Commit the `[~]` change with the first commit, not separately on `main`.

## 4. Analyse

Read the issue body and comments (`gh issue view <n> --comments`), the task row, and what [AGENTS.md](../../../AGENTS.md) points to for the area (guardrails, [ARCHITECTURE.md](../../../ARCHITECTURE.md), [DESIGN.md](../../../DESIGN.md), `docs/designs/`). Use CodeGraph if `.codegraph/` exists.

Then decide:

* **Approval gate.** If the task's `Approval` column says Yes, or it touches `api/**`, `docs/requirements/**`, `tests/golden/**`, `docs/decisions/**`, migrations, manifests or `deny.toml`: draft the proposal (diff, ADR options, scenarios) and **stop for a person's approval in this session**. Do not write protected files without it, and do not use shell writes to get around the prompt.
* **Open questions.** If the issue is ambiguous or conflicts with the code or docs, ask the user. Do not guess.
* Otherwise state the plan briefly: files, tests first, risks.

## 5. Implement

Follow the hard rules in AGENTS.md:

* Test first. Write the failing test or scenario, run it, see it fail, then write the code. A bug fix starts with a regression test.
* No new dependency, ADR, schema change or lint suppression without approval. No skipped tests.
* Small commits, one change each, imperative messages.
* Run `make verify`. Do not go on until it passes. Never report a check you did not run.

## 6. Mark done

When `make verify` is green:

1. In `tasks.md`, change `[~]` to `[x]`. Touch only this row.
2. In the issue body, tick every acceptance checkbox that is really met: read the body, change `- [ ]` to `- [x]` only for items you verified, and update with `gh issue edit <n> --body-file <file>` (write the file in the scratchpad). Leave unmet items open and say why in the PR.
3. Do not close the issue by hand. The PR closes it on merge.

## 7. Open the PR

1. Push the branch.
2. Create the PR with `gh pr create --assignee <login> --title "<task ID>: <summary>"`. If `.github/pull_request_template.md` exists, use it. The body must contain:
   * `Closes #<n>` on its own line, so GitHub links and closes the issue.
   * What changed and why, in a few lines.
   * The seven-part completion report from [architecture.md](../../../docs/guardrails/architecture.md#agent-completion-report), including the red test run and the `make verify` result.
   * Anything left open, and any approvals you were given.
   * End with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`.
3. Check the link: `gh pr view --json closingIssuesReferences`. It must list the issue.
4. Tell the user the PR URL, the issue number, the assignee, and what is left for them (review, approvals).

## Stop conditions

Stop and ask the user if: `gh` is not authenticated, the working tree has unrelated changes you would have to commit, `make verify` cannot be made green without weakening the bar, or the issue turns out to be bigger than one PR (propose a split instead).
