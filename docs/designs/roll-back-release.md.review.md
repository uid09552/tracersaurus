# Review: roll back a release, and the board on a past date

One fresh-context reviewer read `roll-back-release.md` (then named `withdraw-release.md`) and `as-of-board.md` on 2026-12-26, without running anything. The findings are worked in; the revised text was not reviewed again. This is not approval.

| # | Rank | Finding | Answer |
| --- | --- | --- | --- |
| 1 | blocker | Events dated in the future have no defined effect | A rollback later than now is 422; future releases are described |
| 2 | blocker | Two rows of the `registerRelease` table contradict each other | Rows are ordered, scenario added |
| 3 | blocker | "Withdrawn" already means archived in the UI and the contract | Renamed to "rolled back" (`rolledBack`) |
| 4 | major | Repeating the call of an earlier release got 409 | A date is compared with all live releases first |
| 5 | major | A retry without a date can undo a rollback | Put to the approver, REQ-VER-011 listed |
| 6 | major | Undoing a false rollback with a `planned` event leaves a dummy plan | Undone by a `released` event with the same time; the order is stated |
| 7 | major | The stage filter does not answer "what in prod contains this" | Claim removed, filter change kept |
| 8 | major | "End of the day" undefined | Last microsecond of the UTC day, scenario added |
| 9 | major | ADR 0001 and other wording not listed | Listed |
| 10 | major | Requirement numbers collide | REQ-DEP-010 is used; the policy draft says its numbers will change |
| 11 | major | Train progress not mentioned | A rolled back member is not done |
| 12 | major | No isolation test for `stage_publications` | Added |
| 13 | nit | Some behavior has no requirement | Listed; numbers are given when the requirement files are edited |
| 14 | nit | Ties are not symmetric | Stated |
| 15 | nit | Missing scenarios for the past-date board | Added |
